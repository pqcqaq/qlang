# 语法草案

本文分两部分。第一部分是已实现语法，示例都能用 `ql check` 通过。第二部分是未支持的语法设想，只写边界。

判断工具：`target/debug/ql.exe` 0.1.0。先跑 `ql check <file>`：只打印 `ok` 或 `error`，不触发外部 clang 链接。`async` / `await` / `spawn` / `for await` 是旧模型的语法，已被 [并发模型（规范）](/design/concurrency) 取代为 `go` + `scope` + `Task[T]`；S2 起这四种形态解析时直接给迁移诊断，本页样例已按新语法改写，迁移参考 `ql fix --async`。

## 目标

这份文档给出 Qlang 的表层语法骨架，供 parser、formatter、LSP、语义分析和文档生成共享。

设想中的四条取向仍成立：熟悉、稳定、可工具化、少仪式感。当前落地程度见下表。

## 怎么读这份文档

每节第一句给结论：已实现或未支持。已实现再给语法形式和示例。

三条注意：

- 示例只覆盖能编译的部分，不能编译的写法不出现在示例里。
- `ql check` 比 `ql build` 宽。check 过、后端仍有缺口的地方会在正文点名。
- 单个文件里未解析的包路径不报错。跨包符号以 `.qi` 接口为准。

| 语法点 | 状态 |
| --- | --- |
| 模块路径 `.`、`use`、分组导入、别名导入 | 已实现 |
| 泛型 `[T]`、长度泛型 `[T, N]`、`[T; N]`、`[v; N]` | 已实现 |
| `struct`、`data struct`、`enum`、`trait`、`impl` | 已实现 |
| `&self` / `&mut self` / `self` / `var self` / `move self` | 已实现 |
| `extend`（用户定义类型） | 已实现 |
| `extend`（`Int`、`String` 等内建类型） | 已实现（2026-11-30）；方法经 `use` 后可跨模块、跨包使用（2026-12-02 实测） |
| 命名参数 | 已实现 |
| 参数默认值 | 未支持 |
| `for` / `while` / `loop` / `break` / `continue` / `defer` | 已实现 |
| `if` / `match` 表达式、守卫、`..` | 已实现 |
| `?` | 已实现（2026-12-01）：操作数为 `Result[T, E]` / `Option[T]` 时求值为成功载荷，错误原样提前返回；跨包值同样可用（2026-12-02 实测） |
| `Result` / `Option` | 由 stdlib 包提供，非内建 |
| `f"..."` | 仅词法接受，不做插值 |
| `async` / `await` / `spawn` / `for await` | 已删除：S2 起解析即给迁移诊断（`async fn` → `fn`、`await t` → `t.join()`、`spawn f()` → `go f()`、`for await` → `for`），存量代码用 `ql fix --async` 迁移（见 [并发模型](/design/concurrency)） |
| `Task[T]` | 已实现；仿射句柄语义按 [并发模型](/design/concurrency) S1 落地 |
| `extern "c"` 块与顶层声明 | 已实现 |
| `unsafe fn` / `unsafe` 块 | 已实现 |
| `pub` | 已实现 |
| `as` 整型转换 | 已实现（整型互转，以及指针互转与指针转整数） |
| `is` / `satisfies` | 未支持 |
| `cleanup {}` 块 | 未支持 |
| `@test` 等属性 | 未支持 |
| 宏 | 未支持 |
| map 字面量、字符字面量、浮点字面量 | 未支持 |

## 第一部分：已实现语法

### 一个完整示例

下面这段代码 `ql check` 和 `ql build --emit llvm-ir` 都通过。

```ql
package http.server

use std.result.Result

pub data struct Config {
    host: String,
    port: Int,
}

pub enum HttpError {
    Io(Int),
    InvalidRequest(String),
}

impl Config {
    pub fn addr(self) -> String {
        f"{self.host}:{self.port}"
    }
}

fn parse_port(raw: Int) -> Result[Int, HttpError] {
    match raw > 0 {
        true => Result.Ok(raw),
        _ => Result.Err(HttpError.InvalidRequest("invalid port")),
    }
}

fn handle(port: Int) -> Result[Int, HttpError] {
    defer finish(port)
    return Result.Ok(port)
}

fn finish(port: Int) -> Void { }

pub fn serve(config: Config) -> Result[Int, HttpError] {
    let port = config.port
    for value in [port, port] {
        go handle(value)
    }
    return Result.Ok(port)
}

fn main() -> Int {
    let config = Config { host: "127.0.0.1", port: 8080 }
    let name = config.addr()
    return 0
}
```

两点说明：`f"..."` 只把文本原样输出，不展开 `{...}`；这段示例用 `match` 展开，是因为它也要被 `ql build --emit llvm-ir` 的单文件路径接受——`?` 的传播语义见「错误传播」一节（2026-12-02 实测已实现，其值类型是载荷而不是原 `Result`）。

另一点：示例里的 `async fn`、`for await`、`spawn` 是旧并发语法；并发模型已改为 `go` + `scope` + `Task[T].join()`（见[并发模型](/design/concurrency)），S2 迁移时本示例同步改写。

## 总体风格

当前已落地的取向：

- 模块路径用 `.`，不用 `::`
- 泛型参数用 `[]`，不用 `<>`
- 闭包用 `=>`
- 实例化用命名字段加关联函数
- 方法放在 `impl` 或 `extend` 块

## 1. 词法系统

### 标识符

已实现。标识符由 Unicode 字母、数字和下划线组成，不能以数字开头。保留字不能直接当标识符。

与外部系统对接时可用转义标识符，写法是反引号包裹。

```ql
struct Tagged {
    `type`: String,
}
```

判定依据：`crates/ql-lexer/src/lexer.rs:343`（转义标识符）、`crates/ql-lexer/src/lexer.rs:520`（标识符字符规则）。

### 命名约定

不是强制语法，只是风格约定：

- 包、模块、文件名：`snake_case`
- 局部变量、函数、字段：`snake_case`
- 类型、`trait`、枚举变体：`PascalCase`
- 常量：`SCREAMING_SNAKE_CASE`

### 注释

已实现行注释与块注释。二者都不产生 token。`///` 也只是行注释，没有文档注释机制，不会附着到声明。

```ql
// 行注释

/*
   块注释
*/

/// 三斜线也只是行注释
```

### 保留字

已实现下列关键字。它们由 lexer 统一保留。

`package` `use` `pub` `const` `static` `let` `var` `fn` `async` `await` `spawn` `defer` `return` `break` `continue` `if` `else` `match` `for` `while` `loop` `in` `where` `struct` `data` `enum` `trait` `impl` `extend` `type` `opaque` `extern` `unsafe` `is` `as` `satisfies` `none` `true` `false` `self` `move`

`data` 是保留字，只用于 `data struct` 声明（可复制 struct）。把它当普通标识符用（例如字段名 `data: Int`）会在解析期报 ``expected field name, found reserved keyword `data`: `data` starts a `data struct` declaration, so it cannot be used as a name here; rename it or write it as an escaped identifier``，而不是含糊的语法错误；确实需要同名时用转义标识符 `` `data` ``（**实测于 2026-12-06**）。

注意：`is`、`satisfies` 只是占位保留字，没有对应语法（见第 8 节）。`as` 已是表达式级的整型转换，也仍用于导入别名。`async`、`await`、`spawn` 是旧并发语法的保留字（S2 起仅用于迁移诊断，见[并发模型](/design/concurrency)）。

判定依据：`crates/ql-lexer/src/lexer.rs:524`、`crates/ql-lexer/src/token.rs:102`。

### 字面量

已实现整数、字符串、布尔和 `none` 字面量。

字符串字面量支持 C 风格转义，lexer 在词法阶段把转义解码成字节：

| 转义 | 含义 |
| --- | --- |
| `\n` | 换行（`0x0A`） |
| `\t` | 制表符（`0x09`） |
| `\r` | 回车（`0x0D`） |
| `\\` | 反斜杠 |
| `\"` | 双引号 |
| `\0` | NUL（`0x00`） |
| `\xNN` | 一个字节，`NN` 为两位十六进制；只接受 `0x00..=0x7F` |

字符串按字节存放（`String` 的 LLVM 表示是 `{ ptr, i64 }`，**实测于 2026-12-06**），所以 `"a\nb"` 是 3 字节（`0x61 0x0A 0x62`），不是 4 字节（`a`、反斜杠、`n`、`b`）；`s[i]` 与 `for byte in s` 看到的是解码后的字节。`\xNN` 只接受 ASCII，是因为字符串载荷是 UTF-8 文本：`\x80` 无法既表示一个字节又保持合法 UTF-8，所以词法阶段直接报错，而不是悄悄重新编码（**实测于 2026-12-06**）。

未知转义（如 `"\q"`）、不完整的 `\x`（如 `"\x1"`）与越界的 `\xNN` 都在词法阶段报错，并给出该转义的确切 span；没有转义的既有字面量保持源码字节不变。转义不影响 `f"..."` 的文本原样输出规则。

```ql
fn main() -> Int {
    let a = 0xff
    let b = 0b1010
    let c = "hello"
    let d = true
    let small: U8 = 200
    let offset: I32 = -5
    return 0
}
```

整数、字符串与布尔字面量的类型按期望类型落地：`let small: U8 = 200` 通过；超出范围报 ``integer literal `300` does not fit `U8``。**没有类型注解时按 `Int` 检查**：`let big = 18446744073709551616` 报 ``integer literal `18446744073709551616` does not fit `Int``，不会静默截断成 0；`match` 的整型模式同样按被匹配类型检查范围。`-9223372036854775808` 与 `18446744073709551615` 分别是 `I64` 与 `U64` / `USize` 的合法取值。

`none` 只作裸指针的空值，类型由上下文给出（落在 `Ty::Pointer` 上）。

```ql
use std.option.Option

fn main() -> Int {
    let missing: *const U8 = none
    let absent: Option[Int] = Option.None
    if absent.is_some() {
        return 1
    }
    return 0
}
```

`none` 不能当 `Option` 的空值：`let absent: Option[Int] = none` 报 ``none` is only supported as a raw pointer value, found `std.option.Option[Int]``。`Option` 的空值写 `Option.None` 或 stdlib 的 `none_option()`。

未支持：浮点字面量、字符字面量。`3.14` 与 `'a'` 都会在 lexer 或 parser 报错。`f"..."` 只做词法接受，见文末「未支持清单」。

## 2. 模块与导入

### 包声明

已实现。文件可显式声明模块路径，也可省略。

```ql
package compiler.parser
```

`.` 是命名路径分隔符，不用 `::`。

### 导入

已实现点分路径、分组导入和 `as` 别名。

```ql
use std.result.Result
use std.result.ok
use std.result.{ok, err}
use std.result.ok as ok
use std.option.Option as Option
```

规则：

- `.` 是命名路径分隔符
- 分组导入可混用别名
- 未支持 wildcard 导入，`use std.result.*` 会报错

单文件检查不解析包路径：`use no.such.pkg` 不报错。要判符号是否存在，得让编译器读取 `.qi` 接口。

### 可见性

已实现“默认私有 + `pub`”。

```ql
pub fn visible() -> Int {
    return 1
}
```

未支持 `pub(package)` 与 `pub(module)`，写 `pub(package)` 会解析失败。

## 3. 声明系统

### 顶层声明

已实现这些顶层声明：`const`、`static`、`type`、`opaque type`、`struct`、`data struct`、`enum`、`trait`、`impl`、`extend`、`fn`、`extern`。

回归素材：`fixtures/parser/pass/phase1_declarations.ql` 覆盖了整套声明。

### 常量与静态值

已实现。

```ql
const DEFAULT_PORT: Int = 8080
static BUILD_LABEL: String = "dev"
```

约定：

- `const` 用于编译期常量，每次引用都在编译期折叠成初始值表达式
- `static` 拥有存储对象：标量类型（各整数类型、`Bool`，以及初值为 `none` 的裸指针）且初值可在编译期折叠时，MIR 为它建一个模块级全局，后端发出 `@ql_<模块>_<序号>_<名字> = internal global <类型> <初值>`（`pub static` 去掉 `internal`），读写都经过该全局，因此对它的赋值可观察
- 初始化时机：全局由链接器/加载器在 `main` 之前用静态初值初始化一次，没有运行期初始化函数；不同翻译单元之间不保证初始化顺序（与 C 相同）
- `static` 的初始值必须能在编译期折叠；否则该 static 没有存储对象，读它仍是折叠初始值，赋值仍报 `cannot assign to static`
- 可赋值范围与存储条件一致（标量 + 编译期初值）；聚合类型与运行期初值的 static 只有可折叠的读语义
- 在 `const` 初值、数组长度、`match` 分支模式等**要求编译期常量**的位置，`static` 仍按初始值折叠——这是有意的限制：改变量在 `static` 上的写入不会改变这些位置
- 跨包：`pub static` 出现在 `.qi` 接口里，消费方按依赖桥重新声明它；因为它是外部可见的（不带 `internal`），同一个链接产物里**只有一个定义**，所有消费方与依赖本身读写的是同一个对象。2026-12-03 实测：依赖包导出 `pub static COUNT: Int = 0` 与 `bump`/`read`，消费方 `dep_bump()` 后再经中间包 `bump_a()` 加一、再 `dep_read()` 读到 **2**（若各持副本会读到 1）。`const` 相反，仍然按初始值在各处折叠
- 单线程：`static` 没有同步语义；v1 并发是单 OS 线程协作式调度（见[并发模型](/design/concurrency)），但跨任务共享同一 static 仍需自行保证不并发写

### 类型别名与不透明类型

已实现 `type` 别名，`opaque type` 可声明。

```ql
type Port = Int
opaque type UserId = U64
```

边界：

- `type` 是纯别名，`let p: Port = 1` 可以通过
- 非 opaque 的 `type` 别名在成员访问、方法解析（`impl` 与 `extend` 的接收者）、下标与下标赋值投影上一律透明：`type Points = [Int; 2]` 的 `points[1]` 可读可写，`type Port = Int` 叠加 `extend Port` 的方法也能直接调用
- 泛型别名按实参展开：`type Pair[T] = (T, T)` 的 `Pair[Int]` 可以赋值和下标（下标语法 `pair[1]` 可用；点号元组字段 `pair.0` 仍是 parser 缺口）
- 别名环报一条诊断而不是被深度上限静默截断，经容器的环同样能抓到：`type A = B` 加 `type B = A` 报 ``cyclic type alias `A`; the chain is A -> B -> A``，`type A = [A; 3]` 同理
- 后端同样按别名目标分派，不再是「不支持」：别名参数的字段投影、别名 `enum` 的 `match`、别名 `struct` 的解构模式、别名泛型 `struct` 的字面量都直接 lowering（**实测于 2026-12-03**，回归 `crates/ql-codegen-llvm/src/tests/transparent_type_alias.rs`）
- `opaque type` 造出独立类型，可以给变量标注，但仍无法从底层值构造。`let id: UserId = 1` 报类型不匹配；`1 as UserId` 报 ``cast from `Int` to `UserId` is not supported by `as` yet; only integer to integer, pointer to pointer, and pointer to integer casts are supported``。`as` 不认 opaque 别名，把底层值变成 `UserId` 仍是缺口

## 4. 类型声明

### `struct`

已实现命名字段结构体。

```ql
pub struct Socket {
    fd: Int,
    open: Bool = true,
}
```

规则：

- 只用命名字段，没有 tuple struct
- 字段可声明默认值
- 未给默认值的字段必须在实例化时显式给出

注意：省略带默认值字段的 struct 字面量能过 `ql check`。但 LLVM 后端目前会 panic（`crates/ql-codegen-llvm/src/renderer.rs:6312`）。要 `ql build` 就先写全字段。

### `data struct`

已实现声明，自动支持 `==` 比较。

```ql
pub data struct User {
    id: Int,
    name: String,
    age: Int = 0,
}
```

当前可用：`Eq` 语义的 `==`。

未支持 `copy(...)`、`Debug`、`to_string` 这类派生。写 `p.copy()` 会报 `unknown member `copy``。

### `enum`

已实现三种变体形式：单元、元组式、命名字段式。

```ql
pub enum Message {
    Ping,
    Text(String),
    Move { x: Int, y: Int },
}
```

### `trait`

已实现 `trait` 声明、默认方法体，以及 `impl Trait for Type`。

```ql
pub trait Writer {
    fn write(var self, bytes: Int) -> Int
    fn flush(var self) -> Int
}

data struct Buffer {
    used: Int,
}

impl Writer for Buffer {
    fn write(var self, bytes: Int) -> Int {
        self.used = self.used + bytes
        return self.used
    }

    fn flush(var self) -> Int {
        return self.used
    }
}
```

trait 方法带函数体时，该方法由 trait 提供：`impl` 不必重述它，`value.method()` 照常解析成实现类型上的成员，泛型体里 `[T: Trait]` 的 `value.method()` 也解析在同一 trait 声明上（`crates/ql-typeck/src/typing.rs` 的 `select_trait_default_method`）。后端只能发射 receiver 类型是具体 `impl`/`extend` 目标的方法，所以桥接阶段把 trait 的默认方法体原样复制成一个 `extend Type { ... }` 块（`crates/ql-cli/src/trait_default_method_forwarders.rs`），让 `ql check` 与 `ql build` 看到同一份代码。

边界：只做签名与实现匹配，`where` / `[T: Trait]` 上界会在调用点检查实参类型是否实现该 trait（见 5 节），不做完整 trait solver；跨包的 `impl Trait for DepType` 尚未桥接（接口产物只记录 `pub` 方法，消费方也还不知道它需要哪些具体类型）。

## 5. 泛型系统表层语法

### 泛型参数

已实现 `[T]` 形式的类型参数，函数、struct、`impl`、`trait` 都可带。

```ql
fn identity[T](value: T) -> T {
    return value
}

struct Box[T] {
    value: T,
}
```

未支持调用点的显式类型实参：`identity[Int](1)` 会被当成索引访问并报错。类型参数靠推断。

### `where` 子句

已实现语法与解析。上界 `K: Eq` 与 `[K: Eq]` 记录同一件事：`K` 只能取实现了 `Eq` 的类型。调用点会检查推断出的类型实参是否实现该上界，未实现时报

```
error: <file>:<line>:<col>: type `Value` does not implement `Named`, which the bound on `T` requires
      return shout(value)
                   ^^^^^ argument has no matching `impl`
```

```ql
fn merge[K, V](left: K, right: V) -> K
where
    K: Eq,
    V: Eq
{
    return left
}
```

边界：只检查"实参类型有没有一个匹配的 `impl`/`extend`"，不做传递闭包、不检查 `impl` 自身 `where` 子句、不做关联类型的约束求解。上界里的 trait 按路径最后一段在声明模块内按名解析（`crates/ql-resolve/src/resolver.rs` 的 `resolve_where_clause` 只解析 `predicate.target`，不解析 `bounds`），因此同名 trait 在不同模块里需要限定写法。

### 长度泛型与数组类型

已实现数组长度参数 `[T, N]`、数组类型 `[T; N]` 和重复数组字面量 `[v; N]`。

```ql
fn head[N](values: [Int; N]) -> Int {
    return values[0]
}

fn main() -> Int {
    let fixed: [Int; 3] = [7; 3]
    return head(fixed)
}
```

`N` 在函数体内可当 `Int` 读，stdlib 的 `std.array`、`std.core` 大量使用这一形式。

规则与限制（实测于 2026-12-06，W2 phase2）：

- 长度参数只能出现在数组长度位置与函数体内“已经由数组长度绑定”的位置；`return N`、`[value; N]`、`values[N - 1]` 都按实例化折叠成具体整数。`N` 若不在任何数组长度位置出现却被当值用，报 ``generic parameter `N` cannot be used as a value``（note 说明长度参数在调用点替换、没有运行期值）。
- 长度实参来自调用点的具体数组类型，或上下文里已知的数组类型；推不出来时按“需要具体数组长度”报诊断，不会落到后端。
- `extend` 块的泛型参数可以从目标类型隐式读出：`extend [Int; N] { fn head(self) -> Int { ... } }` 的 `N`、`extend [T, N] [T; N] { fn first(self) -> T { ... } }` 的 `T`/`N` 都不必在 `extend` 头里重写；方法按接收者的具体长度各实例化一份。
- 跨包导出的长度泛型函数（`.qi` 里带 `[N]`）可用；跨包数组 `extend` 方法不桥接，消费者会得到 ``unknown member `m` on type `[Int; N]` ``。
- 数组长度位置可以写整数字面量、长度泛型参数，或**初值是整数字面量的模块级 `const`**（实测于 2026-12-06）：`const CAP: Int = 5` 之后 `[Int; CAP]`、`[1; CAP]` 都按 5 折叠；零长度 `[Int; 0]`、`[0; 0]`、`[]` 合法。初值不是整数字面量的 `const`（如 `const N: Int = 2 + 2`）在长度位置不被折叠：重复数组字面量报 ``array repeat length `N` must be an array length generic``（note 说明长度位置只能用整数字面量或整数字面量 `const`），数组类型位置则保留未解析长度名。
- 仍不支持长度表达式：`[Int; 3 + 1]`、`[Int; N + 1]` 在语法层就报 `expected ] after array type`（R10 显式 out of scope）。
- `fn f[N]() -> Int` 这种没有长度位置的泛型参数无法在调用点给出值实参（`f[3]()` 不是合法语法）。

### 类型实例化

类型位置统一写 `Type[Args]`。

```ql
struct Box[T] {
    value: T,
}

fn main() -> Int {
    let boxed: Box[Int] = Box { value: 42 }
    return boxed.value
}
```

规则：

- 类型位置显式写 `Type[Args]`
- 值位置的泛型实参未支持，`HashMap[String, Int].new()` 会报错
- 泛型 struct 字面量靠上下文推断类型，写成 `Box[Int] { value: 42 }` 会解析失败

## 6. 值实例化系统

### 结构体实例化

已实现命名字段实例化和字段简写。

```ql
data struct User {
    id: Int,
    name: String,
}

fn main() -> Int {
    let id = 1
    let name = "Lin"
    let user = User { id, name }
    return user.id
}
```

带默认值的字段可省，但后端会 panic，见第 4 节。

### 枚举变体实例化

已实现三种变体写法。

```ql
pub enum Message {
    Ping,
    Text(String),
    Move { x: Int, y: Int },
}

fn main() -> Int {
    let ping = Message.Ping
    let text = Message.Text("hello")
    let moved = Message.Move { x: 10, y: 20 }
    return 0
}
```

### 关联构造函数

已实现。关联函数用类型名调用。

```ql
data struct User {
    id: Int,
}

impl User {
    pub fn from_id(id: Int) -> User {
        return User { id }
    }
}

fn main() -> Int {
    let user = User.from_id(1)
    return user.id
}
```

`Self` 类型未支持，返回类型要写具体类型名。

### 集合字面量

已实现数组字面量、重复数组字面量和元组字面量。

```ql
fn main() -> Int {
    let nums = [1, 2, 3]
    let zeros = [0; 4]
    let pair = (1, "a")
    return 0
}
```

未支持 map 字面量。`["alice": 10]` 会报 “expected `]` after array literal”。`std.collections` 也不存在。

## 7. 函数与方法系统

### 函数声明

已实现。

```ql
pub fn add(left: Int, right: Int) -> Int {
    return left + right
}
```

规则：

- 形参名在前，类型在后
- 返回类型用 `->`，无返回值写 `Void`
- 函数体是块表达式

### 函数类型

已实现 `(A, B) -> C` 形式的一等函数类型。

```ql
fn apply(f: (Int) -> Int, value: Int) -> Int {
    return f(value)
}

fn main() -> Int {
    let inc: (Int) -> Int = (x) => x + 1
    return apply(inc, 1)
}
```

### 闭包

已实现 `=>` 闭包，参数类型可省略，也可反向标注。

```ql
fn main() -> Int {
    let double = (x) => x * 2
    let sum = (a, b) => a + b
    let block = (x) => {
        x + 1
    }
    return block(double(1))
}
```

### 闭包捕获

已实现同函数内的隐式捕获（2026-12-07，M5 P0/P1）：闭包可以捕获不可变局部绑定**与函数参数**，
只要该闭包值只在定义它的函数内被调用——绑定后直接调用、别名调用、括号化变量调用，以及
闭包字面量**立即调用**（`((x: Int) => x + prefix)(40)`）都可用。

```ql
fn main() -> Int {
    let prefix = 2
    return ((x: Int) => x + prefix)(40)
}
```

未实现、会给出明确编译错误（不再崩溃）：**拥有型** `move` 捕获（`String`/`TaskHandle`/带 Drop 的 struct）、捕获闭包**逃逸**出定义函数
（作实参、作返回值、进数组/结构体后再调用、循环里切换闭包值），以及捕获可变绑定或
模式绑定。无捕获闭包仍可像普通函数指针一样当值传递，`(A) -> B` 的 ABI 不变。

### 方法定义

已实现 `impl` 块与三种 receiver。

```ql
data struct User {
    name: String,
}

impl User {
    pub fn new(name: String) -> User {
        return User { name }
    }

    pub fn display_name(self) -> String {
        return self.name
    }

    pub fn rename(var self, next: String) -> Void {
        self.name = next
        return
    }

    pub fn into_name(move self) -> String {
        return self.name
    }
}
```

注意：`-> Void` 函数体以赋值结尾时要补一个 `return`。否则赋值表达式的值被判为函数返回值，报 “function body has type mismatch: expected `Void`, found `String`”。

### receiver 规则

已实现：

- 首参数是接收者（`&self` / `&mut self` / `self` / `var self` / `move self`）：实例方法
- 首参数不是接收者：关联函数
- `&self`：按引用传入、方法体只读；调用点不要求可写 place，`let` 绑定、参数与临时值都能调
- `&mut self`：按引用传入、修改会写回调用者；调用点要求可写 place（`var` 绑定、字段、下标）
- `var self`：`&mut self` 的另一种拼写，语义与生成的代码都相同
- `self`：按值传入一份副本，不能写回
- `move self`：消费接收者

`var self` / `&mut self` 的写回已验证：连续两次 `u.bump()` 都读到上一次的修改。`&self` 写 `self.f` 报 ``cannot assign to immutable receiver `self`; use `var self```；`&self` 方法不需要可写 place（`let p = ...; p.size()`）。

```ql
struct Counter { value: Int }

impl Counter {
    fn bump(&mut self, amount: Int) -> Int {
        self.value = self.value + amount
        return self.value
    }

    fn current(&self) -> Int {
        return self.value
    }
}

fn main() -> Int {
    var counter: Counter = Counter { value: 0 }
    counter.bump(1)
    counter.bump(2)
    if counter.current() != 3 {
        return 1
    }
    return 42
}
```

### 命名参数与默认参数

命名参数已实现。参数默认值未支持。

```ql
fn connect(host: String, port: Int) -> Int {
    return port
}

fn main() -> Int {
    return connect(host: "localhost", port: 8080)
}
```

规则：

- 调用点可全用命名参数
- 不允许位置参数夹在命名参数后面
- 参数表里写 `port: Int = 8080` 会报 “expected `)` after parameter list”。默认值只支持 struct 字段

### 调用方式

```ql
data struct User {
    name: String,
}

impl User {
    pub fn new(name: String) -> User {
        return User { name }
    }

    pub fn display_name(self) -> String {
        return self.name
    }

    pub fn rename(var self, next: String) -> Void {
        self.name = next
        return
    }
}

fn main() -> Int {
    let user = User.new("Lin")
    let before = user.display_name()
    user.rename("NewName")
    let after = user.display_name()
    return 0
}
```

三种形式：`user.method()`、`Type.assoc()`、`user.method(arg)`。

### 关联函数与方法引用

关联函数可直接当值。实例方法引用也已实现：取 `u.get` 得到一个可调用的值。

```ql
data struct User {
    id: Int,
}

impl User {
    pub fn get_id(self) -> Int {
        return self.id
    }
}

fn main() -> Int {
    let user = User { id: 7 }
    let get = user.get_id
    return get()
}
```

### 扩展方法

`extend` 对用户定义类型已实现，能定义并调用新方法。

```ql
data struct User {
    n: Int,
}

extend User {
    fn twice(self) -> Int {
        return self.n + self.n
    }
}

fn main() -> Int {
    let user = User { n: 5 }
    return user.twice()
}
```

`extend` 对内置类型同样可用：`extend Int { pub fn double(self) -> Int { return self + self } }` 之后 `3.double()` 走这条路，`extend String`、`extend [Int; 3]` 也一样。`extend [T; N]` 里的 `T` 与 `N` 由 target 隐式声明，但这种泛型方法**只能解析与检查、还不能生成代码**（后端对带泛型的接收者报 `does not support receiver parameter type`）。

边界：`impl` 只对名义类型可用，内置类型上没有 `impl`，只能写 `extend`。方法不存在时报 ``unknown member `name` on type `T``。

## 8. 表达式系统

### 基础表达式

已实现的写法：

- 字面量
- 标识符与路径
- 元组、数组与重复数组字面量
- 结构体与枚举实例化
- 块表达式
- 函数调用、方法调用
- 字段访问、索引访问
- 闭包

未支持：map 字面量（见第 6 节）。

### 一元与二元运算符

已实现的一元运算符：

| 写法 | 语义 | 门控 |
| --- | --- | --- |
| `-x` | 取负（`Int`） | 无 |
| `!x` | 逻辑非（`Bool`） | 无 |
| `~x` | 按位取反（`Int`） | 无 |
| `*p` | 解引用裸指针 | 要在 `unsafe {}` 里 |
| `&x` | 取地址（只接受局部绑定、参数、`self`，及由它们投影出的字段/元素，如 `&holder.value`、`&values[i]`） | 要在 `unsafe {}` 里 |

二元的算术、比较与逻辑运算符之外，位运算也已实现，操作数都要求 `Int`：

```ql
fn main() -> Int {
    let mask: Int = 12
    let flag: Int = 4
    let hit = mask & flag
    let either = mask | flag
    let flipped = mask ^ flag
    let low = mask & 0b1
    let up = mask << 2
    let down = mask >> 1
    return hit + either + flipped + low + up + down
}
```

`&` 是上下文敏感的：**前缀位置是取地址，中缀位置是按位与**。`unsafe { &slot }` 是取地址；`a & b` 是按位与。位运算 `&` / `|` / `^` / `<<` / `>>` / `~` 接受全部 12 种整数类型（`Int`、`UInt`、`I8`–`I64`、`ISize`、`U8`–`U64`、`USize`），实测于 2026-12-03；规则是：两个操作数必须同一种整数类型（不做隐式加宽，`Int & UInt` 仍报错），结果类型就是该操作数类型（不固定为 `Int`），`~` 保持操作数类型，移位的宽度检查按值自身的位宽。`U8` 与 `U8` 现在合法；`U8 << 8` 在编译期报 ``shift amount `8` is out of range for `U8```。两整数类型不同报 ``bitwise operator `&` expects two operands of the same integer type, found `Int` and `UInt```；非整数操作数仍报 ``bitwise operator `&` expects `Int` operands, found `String` and `Int```。

二元优先级从低到高：`||`、`&&`、`==` / `!=`、`<` / `<=` / `>` / `>=`、`|`、`^`、`&`、`<<` / `>>`、`+` / `-`、`*` / `/` / `%`。`as` 是后缀运算符，优先级高于上表全部二元运算符，且可链式（`small as U8 as Int`）。

指针上的 `*`、`&`、`+`、`-`、`<` 都归 `unsafe` 门控，见第 12 节。

### 字符串拼接

`+` 只接受数值与指针操作数，**`String` 不能用 `+` 拼接**：`a + b` 报 ``binary operator `+` expects numeric operands, found `String` and `String```（实测于 2026-12-06），诊断同时带一条 note 指向 `concat`。拼接用 `std.string` 给 `String` 挂的 `extend String` 方法 `concat`，方法要导入才挂到 `String` 上：

```ql
use std.string.String.concat
// 也可以组导入：use std.string.String.{concat, len}

fn compose(a: String, b: String) -> String {
    return a.concat(b)
}
```

`a.concat(b)` 返回新的 `String`。实测于 2026-12-06：`"ab".concat("cd")` 之后 `joined.len()` 得 4、`joined[1]` 读到 98（`'b'`）。跨包依赖包里 `extend String { pub fn ... }` 定义的方法同理，导入写成 `use <包名>.String.<方法名>`；依赖包定义了这个方法但消费者没导入时，`unknown member` 诊断会追加一条 note 指出是哪个包定义、导入该怎么写。两点限制：**单文件入口没有依赖桥**，同一个导入在单文件下解析不到成员，`a.concat(b)` 仍报 `unknown member`，所以字符串方法只在整包编译（`ql build <目录>`）时可用；`f"..."` 前缀只被词法接受、不做插值（见第 1 节），拼字符串不要依赖 f-string。数组同样不能用 `+` 拼接。

### 块表达式

已实现。块尾表达式是返回值。

```ql
fn main() -> Int {
    let port = {
        let raw = 8080
        raw + 1
    }
    return port
}
```

显式 `return` 结束当前函数。

### 字段访问与索引

已实现字段访问和数组索引，支持链式下标。

```ql
fn main() -> Int {
    let matrix = [[1, 2], [3, 4]]
    let cell = matrix[0][1]
    let user = Config { host: "h", port: 1 }
    return user.port + cell
}

data struct Config {
    host: String,
    port: Int,
}
```

边界：

- 字符串索引未支持，`text[0]` 会报错
- 元组下标 `pair.0` 未支持，用解构取值

### 调用与链式调用

已实现 `a.f().g()` 形式的链式调用。没有隐式管道运算符。

### 类型测试与转换

`is` 与 `satisfies` 未支持，两者仍是只有词法的保留字，没有对应表达式语法。

- `if value is Text { ... }` 在 parser 报 ``expected `{` to start block``
- `{ ... } satisfies ServerConfig` 报 `expected expression`

`as` 已实现：整型互转（`Int`、`U8`、`U64`、`USize` 等整型之间）、指针互转、指针转整数：

```ql
fn main() -> Int {
    let wide: Int = 300
    let narrow: U8 = wide as U8
    let back: Int = narrow as Int
    return back
}
```

`as` 是后缀运算符，高于所有二元运算符，可链式。既不是整型互转也不是指针互转/指针转整数的转换报 ``cast from `Bool` to `Int` is not supported by `as` yet; only integer to integer, pointer to pointer, and pointer to integer casts are supported``。指针互转（`*mut Int as *mut U8`、`*mut U8 as *mut Int`）与指针转整数（`*mut U8 as Int`）已实现并可通过 `ql build` 跑到运行期（2026-12-02 实测）。

运行期类型判定需要后续设计，当前没有替代语法。

## 9. 语句与控制流

### 变量绑定

已实现 `let` 与 `var`。不可变绑定赋值报错。

```ql
fn main() -> Int {
    let name = "qlang"
    var retries = 0
    retries = retries + 1
    return retries
}
```

```text
error: cannot assign to immutable local `x`; declare it with `var`
```

### 解构绑定

已实现元组、数组和 struct 解构。

```ql
fn div_rem(left: Int, right: Int) -> (Int, Int) {
    return (left / right, left % right)
}

fn main() -> Int {
    let (q, r) = div_rem(10, 3)
    let [first, second] = [1, 2]
    return q + r + first + second
}
```

`let` 和 `var` 只接受不可失败模式。可能失败的绑定（常量、枚举变体、字面量，或内部含有这类子模式的元组/数组/struct 模式）放进 `match`。

```ql
enum Opt { Some(Int), None }

const LIMIT: Int = 2

fn main(opt: Opt) -> Int {
    let Opt.Some(value) = opt                 // error: 可能失败
    let LIMIT: Int = 5                       // error: 可能失败
    match opt {
        Opt.Some(value) => value,
        Opt.None => 0,
    }
}
```

```text
error: `let` accepts only an irrefutable pattern, but enum variant pattern `Opt.Some` can fail to match; the binding would be skipped instead. Move it into a `match`
```

### 赋值

已实现变量赋值、字段赋值和索引赋值。

```ql
data struct Config {
    host: String,
    port: Int,
}

fn main() -> Int {
    var retries = 0
    retries = retries + 1

    var user = Config { host: "h", port: 1 }
    user.port = 8080
    return retries
}
```

**块状表达式作语句不需要分号**。`if`、`match`、`unsafe { }` 与裸块自身以 `}` 收尾，右花括号就是语句边界；**以调用或下标开头的表达式语句也不需要**（`first(1)`、`h.touch()`、`values[0]`），因为它们不可能是上一行表达式的操作数；其它表达式语句在非尾位置仍需 `;`：

```ql
fn main() -> Int {
    var total = 0
    if total == 0 { total = 1 }
    unsafe { total = total + 1 }
    match total { 2 => { total = 3 }, _ => { total = 4 } }
    touch(total)
    values[0]
    total = total + 1
    return total
}
```

赋值语句可作语句起始被识别，所以相邻两条赋值能正确断开（`a = 1` 换行 `b = 2`）。换行本身不是语句分隔符：`a = 1` 换行 `-5` 仍会被读成 `a = 1 - 5`；一个光秃秃的名字（`s` 换行 `s`）也仍会被读成上一行的一部分，因此那样的一行值语句要写 `;`。`(1)` 换行 `(2)` 同理是一个调用表达式（`cannot call value of type `Int``）。

`*p = v` 指针写穿已实现，但只在 `unsafe {}` 里、且指针必须是 `*mut T`：

```ql
fn store_through(pointer: *mut Int, value: Int) -> Void {
    unsafe {
        *pointer = value
    }
    return
}

fn main() -> Int {
    var slot: Int = 0
    let pointer: *mut Int = unsafe { &slot }
    store_through(pointer, 42)
    return unsafe { *pointer }
}
```

块外写报 `writing through a raw pointer requires an `unsafe` block`；对 `*const T` 写报 ``cannot write through a `*const` pointer; it was not declared `*mut``。写穿作块尾表达式时类型是被写的值，在 `-> Void` 的函数里要像上面那样补 `return`，否则报 ``expected `Void`, found `Int``。

### `if`

已实现 `if` 表达式和语句形式。

```ql
fn main() -> Int {
    let port = 8080
    let result = if port > 0 {
        "ok"
    } else {
        "bad"
    }
    return 0
}
```

无 `else` 的分支类型是 `Void`，不能参与取值。分支永远不产出值——`return`，或调用返回 `Never` 的函数——时该分支是底类型 `Never`，对任何期望类型都兼容，所以另一个分支决定 `if` 的类型；两个分支都落空时整个 `if` 是底类型，可以直接绑给任意注解类型。

### `match`

已实现表达式形式，支持守卫、`..` 忽略剩余字段。

```ql
enum Message {
    Ping,
    Text(String),
    Move { x: Int, y: Int },
}

fn describe(msg: Message) -> String {
    return match msg {
        Message.Ping => "ping",
        Message.Text(text) if text == "x" => "x",
        Message.Text(text) => text,
        Message.Move { x, y } => f"{x},{y}",
    }
}
```

某个臂永远不产出值——`return`，或调用返回 `Never` 的函数——时该臂是底类型 `Never`，与其余臂统一时总是相容，所以 `match` 的类型由真正产值的臂决定；所有臂都落空时整个 `match` 是底类型。两个都产值的臂类型不同仍报 `match arms must produce a consistent type`。

```ql
fn pick(flag: Bool) -> Int {
    return match flag {
        true => { return 7 },
        false => 42,
    }
}
```

### 循环

已实现 `for`、`for await`、`while`、`loop`（`for await` 属旧并发语法，S2 删除，见[并发模型](/design/concurrency)）。

```ql
fn log(item: Int) -> Void { }

fn main() -> Int {
    var retries = 0
    for item in [1, 2, 3] {
        log(item)
    }

    while retries < 3 {
        retries = retries + 1
    }

    loop {
        if retries > 5 {
            break
        }
    }
    return retries
}
```

`for await` 只能在 `async fn` 内使用（旧并发语法；并发模型改为普通 `fn` + `go`/`scope`，`for await` 在 S2 删除，见[并发模型](/design/concurrency)）。

边界：

- `for` 用于定长数组、同元素类型的元组与 `String`（按字节，每轮一个 `Int`）。`for value in 0` 在类型检查就报 “cannot iterate over a value of type `Int`”
- `loop` 是语句。`let x = loop { break 1 }` 会解析失败
- 循环体是语句位置：体尾表达式的值被丢弃，所以体尾 `if/else` **不要求两个分支同型**（`while`、`loop`、`for` 都一样，实测于 2026-12-06）。例如 then 分支尾是 `count = count + 1`（`Int`）、else 分支尾是 `flag = false`（`Bool`）是合法的；在取值位置（如 `let x: Int = if ...`）两个分支仍必须同型，否则报 ``if branches must produce a consistent type``。

### 控制语句

已实现 `return`、`break`、`continue`、`defer`。

```ql
fn main() -> Int {
    defer close()
    return 0
}

fn close() -> Void { }
```

`defer` 进入 MIR 的 cleanup 注册，作用域退出时按 LIFO 执行。

未支持独立的 `cleanup { ... }` 块。`cleanup` 不是关键字，`cleanup { ... }` 会被读成「一个值表达式后接块」，报 ``unresolved value `cleanup``。清理一律用 `defer`。

## 10. 多返回值

已实现基于元组的多返回值。

```ql
fn div_rem(left: Int, right: Int) -> (Int, Int) {
    return (left / right, left % right)
}

fn main() -> Int {
    let (q, r) = div_rem(10, 3)
    return q
}
```

规则：

- 多个值本质是一个元组值
- 复用解构、模式匹配和类型推断
- 没有 Go 风格的独立多返回值机制

错误不走 `(value, err)` 元组，走 `Result[T, E]`。

## 11. 模式系统

已实现这些模式：

- `_`
- 字面量：整数、字符串、布尔、`none`
- 变量绑定
- 元组模式
- 数组模式
- struct 模式，支持字段指定与 `..`
- 枚举变体模式：元组式与命名字段式
- 守卫条件 `if`

```ql
use std.result.Result
use std.result.{Ok, Err}

fn pick(result: Result[Int, Int]) -> Int {
    return match result {
        Ok(value) => value,
        Err(err) if err > 0 => err,
        Err(_) => 0,
    }
}
```

变体名不在 prelude 里。可直接 `use std.result.{Ok, Err}`，也可写全路径 `Result.Ok(...)` / `Result.Err(...)` 后匹配。

未支持 smart cast / 类型收窄。`if` 与 `match` 不做跨语句的类型事实保留，`is` 也没有语法。

## 12. 异步、错误与危险边界

> **异步部分已被取代（2026-12-06）**：`async` / `await` / `spawn` / `for await` 的语法与语义由 [并发模型（规范）](/design/concurrency) 整体替换，S2 删除；本节保留旧实现描述，仅作迁移参考。新写法是 `go` + `scope` + `Task[T].join()`。

### 错误传播

`?` 是**有类型的提前返回**（2026-12-01 落地）。parser 接受 `expr?`（`crates/ql-parser/src/parser/expr.rs:376`）；类型检查见 `crates/ql-typeck/src/typing.rs:1519` 的 `check_question`。

- 操作数是枚举且带 `Ok`+`Err` 或 `Some`+`None` 变体对时，`?` 求值为**成功载荷** `T`。
- 错误路径把**错误载荷原样**装回函数返回类型的同名错误变体（不包装、不 cast），写进返回槽，然后走与 `return` 同一套作用域退出（`defer` 逆序 + 析构），所以错误路径上的清理与正常返回一致。
- 只允许出现在返回 `Result` / `Option` 的函数里；错误类型不一致、枚举不同、操作数不是这两种，各有一条专门诊断（「returns the error unchanged」「cannot propagate ... from a function that returns」「expects a `Result` or `Option` value」）。
- **`?` 的值是载荷，不是原来的 `Result`**：`Result[Int, Int]` 上 `?` 的类型是 `Int`，`Option[Int]` 上是 `Int`。所以 `fn f() -> Result[Int, Int]` 里写 `return g(x)?` 是类型错（`return value has type mismatch: expected `Result[Int, Int]`, found `Int``），要写成 `return Result.Ok(g(x)?)`；要用载荷就 `let value: Int = g(x)?`（2026-12-02 实测）。
- **已知边界**：`defer` 里的 `?` 被后端拒绝（`does not support cleanup lowering yet`）。跨包的 `std.result.Result` / `std.option.Option` 值上 `?` 已可用（2026-12-02 实测 `ramdon_tests/executable_examples/83_sync_result_question_mark_across_packages.ql`，退出码 42），不再是边界。

实际写法（2026-12-02 实测 `ql run` exit 42）：

```ql
use std.result.Result

fn parse_port(raw: Int) -> Result[Int, Int] {
    return match raw > 0 {
        true => Result.Ok(raw),
        _ => Result.Err(0 - 1),
    }
}

fn port_of(raw: Int) -> Result[Int, Int] {
    let port: Int = parse_port(raw)?    // `?` 的值是载荷 Int
    return Result.Ok(port * 2)
}

fn main() -> Int {
    let doubled: Int = match port_of(21) {
        Result.Ok(value) => value,
        Result.Err(code) => code,
    }
    return doubled
}
```

**`use std.result.ok` 这类「返回 `Result` 的自由构造函数」今天还不能用**（2026-12-03 复核仍成立；`extend <builtin>` 方法已另行接通，见 `docs/design/stdlib-api.md` 的 E3）：`ok(value)` / `err(code)` 在 codegen 报 `LLVM IR backend foundation does not support imported value lowering yet`（`crates/ql-codegen-llvm/src/emitter.rs:7065`）；构造 `Result` 请直接用 `Result.Ok(..)` / `Result.Err(..)` 变体路径。
`Result` 与 `Option` 来自 stdlib 包 `std.result` / `std.option`，不是内建类型，也不自动导入。

### 异步

已实现 `async fn`、`await`、`spawn`、`for await`，属最小保守子集。

```ql
async fn work() -> Int {
    return 1
}

async fn run() -> Int {
    let value = await work()
    return value
}
```

规则：

- `await`、`spawn`、`for await` 只能在 `async fn` 内使用
- `async fn main()` 可用
- 最小子集只用保守语义，缺少完整的任务调度模型

`Task[T]` 是显式任务句柄类型，已实现：`spawn` 产出 `Task[T]`，`await` 从它取回 `T`。

```ql
async fn work() -> Int {
    return 1
}

async fn run() -> Int {
    let task: Task[Int] = spawn work()
    let value: Int = await task
    return value
}
```

判定依据：`crates/ql-typeck/src/types.rs:321-327`（`Task` 单段路径映射为 `Ty::TaskHandle`，落点在 `:327`）。

### 并发

```ql
async fn work() -> Int {
    return 1
}

async fn run() -> Int {
    let task = spawn work()
    return await task
}
```

### `unsafe`

已实现 `unsafe fn` 与 `unsafe` 块。它门控的具体语法是裸指针的解引用 `*p`、取地址 `&x`、写穿 `*p = v`，以及指针算术与指针比较。`unsafe fn` 并不免除块内门控：在 `unsafe fn` 体内直接 `return *pointer` 仍报 `dereferencing a raw pointer requires an `unsafe` block`，要在函数体里再包一层 `unsafe {}`。`unsafe` 是词法作用域，不传进闭包体与 `spawn` 的实参表达式：外层 `unsafe { let read = () => *pointer }` 与 `unsafe { spawn work(*pointer) }` 里放在闭包/实参位置的 `*pointer` 都仍报同一条诊断，要在闭包体或实参处再包一层 `unsafe {}`（`let read = () => unsafe { *pointer }`、`spawn work(unsafe { *pointer })`）。这与闭包不继承异步上下文的既有设计一致。`spawn` 是旧并发语法的任务创建；对应新规则是 `go` 的实参表达式同样不继承 `unsafe` 上下文（[并发模型](/design/concurrency) C-12）。

```ql
unsafe fn raw() -> Int {
    return 0
}

fn main() -> Int {
    unsafe {
        return raw()
    }
}
```

### `extern`

已实现 `extern "c"` 块与顶层声明。

```ql
extern "c" {
    fn strlen(ptr: *const U8) -> USize
}

extern "c" pub fn q_add(left: I32, right: I32) -> I32 {
    return left + right
}
```

块内声明与无 body 的顶层声明都是 import，不需要函数体；带函数体的顶层声明是导出，要在体内 `return`（空 body 报 ``function body has type mismatch: expected `I32`, found `Void``）。import 声明**不能带分号**：`extern "c" pub fn q_add(left: I32, right: I32) -> I32;` 报 `expected item declaration`。

边界：

- 后端只接受 `extern "c"`。`extern "rust"` 声明能过 parser，codegen 报 “only supports `extern \"c\"` declarations yet”
- 指针类型与 ABI 细节见 [interop](/design/interop)
- 能力全景见 [当前支持基线](/roadmap/current-supported-surface)

## 14. 完整构造清单

当前可编译的构造：

- 包声明与点分导入、分组导入、别名导入、`pub` 可见性
- `const`、`static`、`type`、`opaque type`
- `struct`、`data struct`、`enum`、`trait`、`impl`、`extend`（用户类型）
- 泛型参数 `[T]`、`where`、长度泛型 `[T, N]`、数组类型 `[T; N]`
- 类型实例化与值实例化、关联函数、实例方法（`&self` / `&mut self` / `self` / `var self` / `move self`）
- 整数、字符串、布尔、`none` 字面量，数组与重复数组字面量
- 字段访问、数组索引、调用、闭包、块表达式
- `if`、`match`、`for`、`for await`（已废弃）、`while`、`loop`、`break`、`continue`、`defer`
- 元组解构与基于元组的多返回值
- 模式匹配：字面量、绑定、元组、数组、struct、枚举、守卫、`..`
- 一元 `-` / `!` / `~` / `*` / `&`，二元算术、比较、逻辑与位运算 `& | ^ << >>`
- 裸指针 `*T` / `*const T` / `*mut T`：声明、取地址、解引用、写穿、算术与比较（`unsafe` 门控）
- `as` 整型转换
- `async`、`await`、`spawn`、`Task[T]`（最小子集；**已废弃**，S2 删除，规范见[并发模型](/design/concurrency)）
- `Result` / `Option`（stdlib 包）
- `unsafe`、`extern "c"`

## 第二部分：未支持与设想

这一部分记录设想，边界用一两句说清。章节号沿用原文，所以 13 排在 14 之后。

## 13. 属性与测试入口

未支持。`@test`、`@deprecated` 这类属性没有语法支撑，`@test` 会报 “expected item declaration”。测试入口当前走 `ql test` 与 test 文件，不靠属性。

## 15. 暂不进入 P0 的语法能力

这些方向暂不实现：

- `:=` 声明语法糖
- 自定义操作符
- 重型宏系统。`vec![...]` 这类宏调用会被当成 `Bool` 取反加索引，报类型错误
- 开放注解元编程
- 隐式类型转换链
- wildcard 导入
- tuple struct
- 模板字符串标签函数
- 默认结构类型

## 未支持清单

| 设想 | 现状 | 边界 |
| --- | --- | --- |
| `?` 错误传播 | 已实现（2026-12-01） | 操作数须是带 `Ok`+`Err` / `Some`+`None` 的枚举、所在函数须返回同类；跨包 `Result`/`Option` 已可用，只剩 `defer` 内仍拒绝 |
| `is` / `satisfies` | 保留字占位 | 无表达式语法 |
| `as` 非整型转换 | 指针互转与指针转整数已实现 | `Bool`、opaque 别名仍报 “only integer to integer, pointer to pointer, and pointer to integer casts” |
| `f"..."` 插值 | 仅词法接受 | 文本原样输出，`{...}` 不展开 |
| 参数默认值 | 未支持 | 只支持 struct 字段默认值 |
| 内建类型的 `extend` | 已实现 | `Int` / `String` / 数组 / 指针 / 元组 / 函数类型都能挂方法；泛型接收者能检查不能生成；跨包 `extend <builtin>` 在 `use` 到方法后可用（`ql run` 与 `ql test` 两条路径都已实测），自由函数形态仍不可用 |
| `copy(...)`、`Debug`、`to_string` | 未支持 | `data struct` 只有 `==` |
| map 字面量与 `std.collections` | 未支持 | 只有数组、重复数组、元组 |
| 浮点与字符字面量 | 未支持 | 只有整数、字符串、布尔、`none` |
| `Self` 类型 | 未支持 | 写具体类型名 |
| 调用点显式类型实参 | 未支持 | 靠推断 |
| 值位置泛型实参 | 未支持 | 类型位置才写 `Type[Args]` |
| `cleanup { }` 块 | 未支持 | 用 `defer` |
| `pub(package)` / `pub(module)` | 未支持 | 只有 `pub` |
| wildcard 导入 | 未支持 | 用分组导入 |
| `extern "rust"` 后端 | 声明可解析 | codegen 拒绝 |
| 属性与宏 | 未支持 | 内建属性也未落地 |
| `///` 文档注释 | 未支持 | 当行注释跳过，不附着声明 |
