# Qlang Stdlib

> 最后同步：2026-12-02（复核成员数、验证命令与包限定调用；同日晚按 `4c350b21` 复测 `std.out` / `std.input` 两个控制台包）

`stdlib` 是仓库内的普通 Qlang workspace。它不是内置 prelude，也不是 registry 包。

它由 `stdlib/qlang.toml` 描述，成员是 **12 个包和 1 个示例**（写作时 10 个包；`std.out` 与 `std.input` 于 2026-12-02 落地）。`ql` 通过本地路径依赖消费它。

## 包

| 包 | 导出函数 | 内容 |
| --- | --- | --- |
| `std.core` | 16 | 标量算术与比较、Int 数组聚合（`sum` / `product` / `average` / `min_of` / `max_of` / `median`） |
| `std.option` | 10 | `Option[T]` 及取值、映射、链式、压平 |
| `std.result` | 12 | `Result[T, E]` 及取值、成功侧/失败侧映射、与 `Option` 互转 |
| `std.array` | 22 | 10 个数组结构 helper（`len` / `at` / `sort` …）+ `Vec[T]` 与 12 个 `vec_*` |
| `std.test` | 6 | 泛型断言：`assert_eq` / `assert_ne` / `assert_some` / `assert_none` / `assert_ok` / `assert_err` |
| `std.string` | 19（**1 个自由函数 + 18 个 `extend String` 方法**） | `String` 的查找、切分、大小写转换、拼接与替换 |
| `std.io` | 17 | `File` 上的 `&self` 读写方法，加 `read_file` / `write_file` 等文件级入口 |
| `std.memory` | 20 | `Box` / `Block` 与 `*_bytes` 系列裸内存操作 |
| `std.strconv` | 6 | `format_int` / `format_hex` / `parse_int` 一族整数与字符串互转 |
| `std.hashmap` | 16 | `HashMap[K, V]` 的 `map_*` 系列插入、查询、删除与按槽遍历 |
| `std.out` | 27（**16 个自由函数 + 11 个 `Line` 方法**） | 写 stdout/stderr：`write*` / `print_*` 一族与 `Line` 行构造器，全部回 `Option[Int]` |
| `std.input` | 4 | 读 stdin：`read_line` / `read_all` / `read_byte` / `read_int`，全部回 `Option`；目录名是 `packages/in`（`in` 是词法关键字），包名是 `std.input` |

导出函数每个包按 `pub fn` 计数（**2026-12-02 实测，HEAD `4c350b21`**，自由函数用 `^pub fn `、方法用 `^    pub fn `）：core 16、option 10、result 12、array 22、test 6、string **1 + 18**、io **12 + 8**、memory 20、strconv 6、hashmap **15 + 1**、out **16 + 11**、in 4，**合计 178 个 `pub fn` = 140 个自由函数 + 38 个类型上的方法**。表里“导出函数”一列是 `pub fn` 总数（string 的 19 就是 1 + 18；写作时的 149 = 140 + 9 既少了 `std.out`/`std.input` 两个包，也把 `std.string` 记成了方法化之前的 21）。

## 示例

`examples/starter` 是 `ql project init --stdlib` 使用的真实 starter 模板。

它同时有 lib 和 bin 两个 target，`src/main.ql` 是 `fn main() -> Int`。

## 推荐 API

命名规则见 `docs/design/standard-library.md` §4：不带类型后缀、一物一名全库唯一、`_ok`/`_err` 表方向、`_or` 表带回退、`_of` 表集合求标量、构造走枚举变体。

### `std.core`

标量：

- `abs(Int) -> Int`、`sign(Int) -> Int`（-1 / 0 / 1）、`compare(Int, Int) -> Int`（三路）
- `min` / `max`（`(Int, Int)` 与 `[Int; N]` 两个重载各自分开：`min`/`max` 收两值，`min_of`/`max_of` 收数组）
- `clamp(value, low, high) -> Int`
- `diff(left, right) -> Int`（无符号差）、`distance(value, low, high) -> Int`（到区间距离）
- `div(value, divisor) -> Option[Int]`、`rem(value, divisor) -> Option[Int]`：除数为 0 时是「商不存在」，用 `match` 或 `unwrap_or` 取值（旧的 `(Int, Bool)` 会同时交出「没算过的 0」和「算失败」两种含义）

数组：

- `sum`、`product`、`average`（`N == 0` 回 0）、`min_of`、`max_of`、`median`（内部就地交换，不跨包调 `array`）

### `std.array`

结构 helper（`T` 与 `N` 都泛型）：

- 形状：`len`、`is_empty`
- 访问：`at(values, index) -> Option[T]`（越界回 `Option.None`）。首/末元素用 `unwrap_or(at(values, 0), d)` / `unwrap_or(at(values, len(values) - 1), d)`
- 查询：`contains`、`index_of(values, needle) -> Option[Int]`（无则 `Option.None`）、`count`
- 谓词：`any(values, (T) -> Bool)`、`all(values, (T) -> Bool)`
- 变换：`reverse`、`sort(values, (T, T) -> Bool)`（比较器收「是否应排在前面」）

`Vec[T]` 是堆上的可增长容器，比数组多出运行期长度：

- 分配：`vec_alloc` / `vec_release` / `vec_element_size`（后两者与 `realloc` / `free` 直接对应，**非泛型**）
- 容器（`Vec[T]` 的方法，2026-12-05 起）：`Vec.new(capacity)`、`&self` 的 `len`/`capacity`/`is_empty`/`at`、`var self` 的 `set`/`push`（容量从 4 起步翻倍）/`pop`/`clear`、`move self` 的 `free

`var self` 的四个方法 `set` / `push` / `pop` / `clear` 就地改调用者**自己的绑定**——接收者按 place 传，所以不需要 `values = vec_push(values, x)` 这种交回，也因此只能对 `var` 绑定调用（对 `let` 绑定调 `push` 报 ``cannot call a `var self` method through immutable binding``）；`push` 容量从 4 起步翻倍，`set` 只回 `Bool`（`false` 表示下标越过当前长度）。`at`（定长数组与 `Vec[T]` 各一个）一律回 `Option[T]`，读不到就是 `Option.None`，不再有 `-1` 或回退值。`var` 参数目前不存在，所以改一个**参数**里的 `Vec` 仍只能由调用者自己持有绑定。

### `std.option`

`Option[T]` 的构造走枚举变体：`Option.Some(v)`、`Option.None`。

- 判断：`is_some`、`is_none`
- 取值：`unwrap_or(value, fallback)`、`unwrap(value)`（`None` 退出进程）、`expect(value, code)`（`None` 以给定码退出）
- 映射：`map(value, (T) -> T)`、`and_then(value, (T) -> Option[T])`、`filter(value, (T) -> Bool)`
- 组合：`or(value, fallback)`（首个 `Some`）、`flatten(Option[Option[T]])`

`map` / `and_then` 的变换是**同入同出** `(T) -> T`，不是 `(T) -> U`：跨包泛型桥接在调用点无法合成新的结果类型（`docs/design/standard-library.md` §6 第 6 条）。`Option[Int] -> Option[String]` 这类映射由调用方自己写 `match`。

### `std.result`

`Result[T, E]` 的构造走枚举变体：`Result.Ok(v)`、`Result.Err(e)`。

- 判断：`is_ok`、`is_err`
- 取值：`unwrap_ok_or(value, fallback)`、`unwrap_ok(value)`（`Err` 退出进程）、`expect_ok(value, code)`
- 映射：`map_ok(Result[T, Int], (T) -> T)`、`map_err(Result[T, E], (E) -> E)`、`and_then_ok(Result[T, Int], (T) -> Result[T, Int])`
- 组合与转换：`or_ok(value, fallback)`、`ok_or(Option[T], error)`、`to_option`、`error_to_option`

`map_ok` / `and_then_ok` 把**错误类型钉在 `Int`**：跨包同名导出必须全库唯一、泛型桥接又要求调用点标注（§6 第 5、6 条），钉住错误侧后这两个函数只需要标注成功侧。失败侧改类型用 `map_err`。

### `std.io` / `std.strconv` / `std.hashmap`

失败一律走 `Result[T, <Domain>Error]`，不用 `-1` 哨兵、不用 `(T, Bool)`、不用 `Int` 状态码；每个包只有**一个**自己的错误枚举（`IoError` / `ParseError` / `MapError`），错误里不塞 errno，需要区分就自己拿 `match` 分支，取退出码用枚举上的 `code` 方法。

- `std.io`：`open(path, mode) -> Result[File, IoError]`；`File` 是唯一的所有者，`is_open` / `read` / `write` / `seek` / `size` 都是 `&self` 方法（`let` 绑定就能连续调用）、`close(move self) -> Result[Int, IoError]` 是唯一的消耗动作，自由函数 `close_file(file) -> Result[Int, IoError]` 保留（体内就是 `file.close()`），析构也会关同一个文件；`read_file -> Result[String, IoError]`（字节数就是 `String` 的长度，失败分支交回的是字面量 `""`，**不能**再交给 `free_string`）、`write_file -> Result[Int, IoError]`（写出的字节数）；`remove_file` / `rename_file` / `create_dir` / `remove_dir` 只在失败时有话说，成功臂是 `Result.Ok(())`，所以回 `Result[Void, IoError]`。`exists(path) -> Bool` 仍是「有没有」的查询，`is_open` 只作诊断。
- `std.strconv`：`parse_int` / `parse_int_radix -> Result[Int, ParseError]`，`ParseError` 区分 `Empty` / `Sign` / `Digit(byte)` / `Overflow` / `BadRadix`。
- `std.hashmap`：`map_insert -> Result[Bool, MapError]`（`Ok(true)` 是新键、`Ok(false)` 是覆盖、`Err(MapError.Grow)` 是长不了）、`map_get -> Option[Int]`、`map_remove -> Bool`、`map_slot_key` / `map_slot_value` 也回 `Option[Int]`。

### `std.out` / `std.input`

两个控制台包，失败同样走 `Result`/`Option`，**不用 `-1` 哨兵**：`std.out` 的 **16 个**写入入口全部回 `Option[Int]`（`None` = 写被拒；`print_u64` 收 `U64`，其余收 `Int`/`Bool`/`String`/`*const U8`），`std.input` 的四个读取入口回 `Option`（`None` = 没有更多输入）。这两个包**没有错误枚举**——“写不出去”与“读不到”都不需要分类原因。

- `std.out`：`write(text)` / `write_line(text)` / `write_bytes(buffer, count)` / `write_newline()` 写 stdout，`write_error` / `write_error_line` / `write_error_bytes` 写 stderr；`print_int` / `print_line_int` / `print_u64` / `print_bool` / `print_line_bool` / `print_hex` / `print_line_hex` / `print_line` 是“按类型分名字”的打印族。**每个打印都带类型名，不是重载**：跨包桥按符号生成 forwarder，同名不同参的两个 `pub fn` 会在链接期撞成 `invalid redefinition of function`。
- `std.out.Line`：`line_new() -> Line`，然后 `text` / `number` / `hex` / `radix` / `boolean` / `byte` / `repeat_byte` / `pad_to` 逐段追加（都是 `var self`，绑定必须 `var`），`len` 看已攒多少字节，`finish(move self) -> String` 交回缓冲（**由调用方 `std.io.free_string` 释放**，`String` 不实现 `Drop`），`write_out_line(move self) -> Option[Int]` 直接写一行。
- `std.input`：`read_line() -> Option[String]`（一行，不含终止符）、`read_all() -> Option[String]`（剩下全部）、`read_byte() -> Option[Int]`、`read_int() -> Option[Int]`。`read_line`/`read_all` 返回的 `String` 由本包分配，**要 `free_string`**；`read_int` 的“不是整数”与“没有输入”都是 `None`。

两个包都可直接 `ql run` 验证：`target/docs-result/probes/out` 打印 `hello` / `42` / `true` / `ff` / `count=7`，exit 42。

### `std.test`

6 个断言全部返回 `0` 通过、`1` 失败：`assert_eq`、`assert_ne`、`assert_some`、`assert_none`、`assert_ok`、`assert_err`。

它**不包装** `std.core` / `std.array` 的函数——对某个库函数结果的断言由调用方自己写 `assert_eq(max_of(values), 9)`。断言只回答「这个谓词成不成立」。

**`assert_eq` / `assert_ne` 目前只对 `Int` / `Float` / `Bool` / `String` 可靠。** 数组与枚举的 `==` 在 `ql check` 阶段通过、在 `ql build` 阶段被后端拒绝：

```
error: LLVM IR backend foundation only supports integer, float, bool, or string equality comparisons
```

所以断言两个数组相等要拆成逐元素断言（`assert_eq(left[0], right[0])`）或 `assert_eq(len(a), len(b))` 加逐元素比较，直到结构相等性落地。

## 已删除的历史 API

迁移前的 `stdlib` 是「按类型后缀拆函数族」：当时的**五包**（core / array / option / result / test，今天已是 **12 个包**）共 171 个导出（`core` 55、`array` 17、`option` 6、`result` 10、`test` 83），名字全部带 `_int` / `_ints` / `_bool` / `_bools` / `_array`。现在净删 115 个（计入 `array` 后来新增的 13 个 `vec_*` 后 184 → 69）。

- `std.core` 删 39 个：`*_bounds_*` 5 个、`lower_bound_int` / `upper_bound_int` / `range_span_int` / `abs_diff_int` 4 个（等价物是 `min` / `max` / `diff`）、`is_*` 16 个、`in_*` / `is_outside_*` 6 个、`is_ascending_ints` / `is_strictly_ascending_ints` / `is_descending_ints` / `is_strictly_descending_ints` 4 个、9 个布尔 wrapper（`not_bool` / `and_bool` / `or_bool` / `xor_bool` / `implies_bool` / `all_bools` / `any_bools` / `none_bools` / `bool_to_int`）。谓词现在由调用方一行写出（`value % 2 == 0`），数组布尔谓词用 `array.any` / `array.all` 加一个 `(Bool) -> Bool`。
- `std.array` 删 14 个结构 helper 与纯转发：`first_array` / `last_array`（并入 `first_or` / `last_or`）、`count_mismatches_array`、`repeat_array`（语言级 `[value; N]`）、`sum_int_array` / `product_int_array` / `average_int_array` / `max_int_array` / `min_int_array`（数值归 `core`）、`all_bool_array` / `any_bool_array` / `none_bool_array`（用 `any` / `all`）。`at_array_or` 由三参改名 `at` 并改为返回 `Option[T]`。
- `std.option` 删构造器 `some` / `none_option`（改走 `Option.Some` / `Option.None`），`or_option` 改名 `or`。
- `std.result` 删构造器 `ok` / `err`，`unwrap_result_or` 改名 `unwrap_ok_or`，`or_result` 改名 `or_ok`，`error_or` 删除（语义由 `error_to_option` 取代）。
- `std.test` 83 → 6：`expect_eq` / `expect_ne` 改名 `assert_eq` / `assert_ne`，`expect_option_some` / `expect_option_none` / `expect_result_ok` / `expect_result_err` 改名 `assert_some` / `assert_none` / `assert_ok` / `assert_err`，其余 77 个转发删除（`merge_statuses` 的等价物是 `std.core.sum`）。
- `_or` / 裸指针 / 语言已有能力 三类冗余入口再删 13 个（2026-12-01）：`std.string.equal`（`String` 的 `==` 已能生成代码）、`std.memory` 的 `at` / `get` / `set` / `fill` / `swap` / `zero_bytes` / `copy_bytes` / `move_bytes` / `realloc_typed`（裸指针手写 `memcpy` 的入口，`Box` / `Block` 与 `*_bytes` 已够）、`std.array` 的 `first_or` / `last_or` / `vec_at_or`（fallback 参形态把 `Option` 的两个分支合并成一个值）。计数：`string` 22→21、`memory` 29→20、`array` 25→22。
- 早前还删过固定 arity 的 helper：`first3_array` / `reverse3_array` / `repeat3_array`、`sum3_int` / `max4_int` / `median3_int` / `all5_bool` / `is_ascending4_int`、`std.test` 的 `expect_*3/4/5` 与 `merge_status3/4/5/6`。

## 类型推断边界

- 带载荷的 `Option.Some(...)`、`Result.Ok(...)`、`Result.Err(...)` 可从 payload 推断。
- 零载荷的 `Option.None` 需要显式上下文。
- 跨包调用泛型函数时调用点要带类型标注：`let mapped: Option[Int] = map(parsed, double)`。不标注直接 `map(parsed, double)` 报 `cannot synthesize direct dependency public function bridge for generic function`。
- 把跨包泛型调用的结果直接嵌进另一层调用（`unwrap_or(map(x, f), 0)`）在 `ql build` 阶段会被拒（`LLVM IR backend foundation does not support imported value lowering yet`），先落到带标注的 `let` 再传进去。

## 本地依赖

带点的包名需要 quoted TOML key：

```toml
[dependencies]
"std.core" = "../stdlib/packages/core"
"std.option" = "../stdlib/packages/option"
"std.result" = "../stdlib/packages/result"
"std.array" = "../stdlib/packages/array"
"std.test" = "../stdlib/packages/test"
```

源码按 package path 平铺导入。模块限定调用今天分两种写法（2026-12-02 实测，探针在 `target/docs-fix/probe/mq`）：`use std.core` 之后直接写 `core.max(2, 1)` **可用**（exit 41）；`use std.core as c` 之后写 `c.max(2, 1)` **也可用**（exit 41）；但把包路径整体写成调用前缀的 `std.core.max(2, 1)` 仍报 `LLVM IR backend foundation cannot lower unresolved names`。回归见 `crates/ql-cli/tests/project_run_dependency_module_qualified_calls.rs:85-95`。

```ql
use std.array.len as len
use std.option.Option as Option
use std.result.Result as Result
use std.test.assert_eq as assert_eq
```

## 创建项目

```powershell
.\target\debug\ql.exe project init <app-dir> --stdlib <repo>/stdlib
.\target\debug\ql.exe project init <workspace-dir> --workspace --name app --stdlib <repo>/stdlib
```

第一条生成 `qlang.toml`、`src/lib.ql`、`src/main.ql` 和 `tests/smoke.ql`。
第二条生成 `packages/app/` 结构。
生成的 starter 直接复制 `examples/starter`。

## 验证

日常签入只需要这四条：

```powershell
.\target\debug\ql.exe project targets stdlib
.\target\debug\ql.exe check --sync-interfaces stdlib
.\target\debug\ql.exe project emit-interface --check stdlib
.\target\debug\ql.exe test stdlib
```

四条都应退出 0。四条现在实测（2026-12-02）：`check --sync-interfaces` **14 行 `ok:`**（**12 个包**的 `src/lib.ql` + starter 的 `lib.ql` 与 `main.ql`）、0 error；`project emit-interface --check` **13 个 `ok interface`**；`test` 是 **13 passed、0 failed**。（此处 2026-12-02 已按 `4c350b21` 复测；`std.out`/`std.input` 各带一个 smoke。）

单独跑一个包要带 `--package`，否则会把整个 workspace 的 smoke 一起跑：

```powershell
.\target\debug\ql.exe test stdlib/packages/core --package std.core
```

不带 `--package` 的 `ql test stdlib/packages/core` 会按整个 workspace 跑（**2026-12-02 实测**：13 个成员，`1 passed; 0 failed`——每个包都按自己的 smoke 建起来了。写作时记的 `1 passed; 10 failed` 是“其余包依赖 `core` 的 `.qi` 而这条路径不带 workspace 解析”那个状态，今天已不复现）。

`unwrap` / `expect` / `unwrap_ok` / `expect_ok` 在失败分支调 `extern "c" fn exit`。`std.option` 把它声明为 `pub extern "c" fn exit(code: Int)`，所以消费方不必自己声明；`std.result` 保持私有（两个直接依赖不能导出同名符号），只调 `std.result` 取值族的程序要在自己的源码里写一份 `extern "c" fn exit(code: Int)`。

## `.qi` 接口产物

- **12 个包**的 `.qi` 和 `stdlib.starter` 的 `.qi` 都在版本控制里，共 **13 个**（2026-12-02 实测）。
- `.gitignore` 用 `*.qi` 加白名单管理：`!stdlib/packages/*/*.qi`、`!stdlib/examples/*/*.qi`。
- `stdlib/qlang.lock` 也在版本控制里。
- `check --sync-interfaces` 重建这些 `.qi`。`project emit-interface --check` 只校验，不写盘。

## 更多命令

单项检查还可以用：

```powershell
.\target\debug\ql.exe project status stdlib --json
.\target\debug\ql.exe project graph stdlib --json
.\target\debug\ql.exe project dependencies stdlib --package stdlib.starter --json
.\target\debug\ql.exe project dependents stdlib --package std.core --json
.\target\debug\ql.exe project lock stdlib --check --json
.\target\debug\ql.exe build stdlib --list --json
```

事实源：`stdlib/packages/*/src/lib.ql`、`stdlib/examples/starter`、smoke tests 和生成的 `.qi`。
