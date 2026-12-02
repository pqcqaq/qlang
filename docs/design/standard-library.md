# 标准库设计

本文给 `stdlib/` 定一份最终形状：Go 标准库的「简洁」是怎么做到的，Qlang 现在偏离在哪，各个包应该导出什么，命名怎么定，怎么迁过去，以及哪些 Go 风格在今天的 Qlang 上做不到、缺哪种语言能力。前六节讲 Go 风格的五包（标量、数组、可选、结果、断言）；第 7 节讲后来落地的三个**不属 Go 形状**的包（`std.string` / `std.memory` / `std.io`）：它们是拿 C ABI 补语言缺口的库层实现，不是新的语言能力。

判定基线：`ql 0.1.0`，`target/debug/ql.exe`。文中每个 `.ql` 示例都用 `ql check <file>` 实跑过，回 `ok` 才写进来。前六节的示例跑在一个镜像了当时五包布局的草稿工作区里（包名 `core`/`array`/`option`/`result`/`test`，该草稿目录已不在仓库里）；第 7 节的示例跑在镜像 `std.string`/`std.memory`/`std.io` 三包布局的草稿工程里，判定版本、`sha256` 与测量时间写在该节开头。按本文落地后仓库里同样的调用前缀是 `std.core` 等。

## 1. Go 标准库简洁在哪

`strings`/`slices`/`strconv` 的「简洁」不是写得短，是四条判据同时成立：

1. **一包一职责，且职责是「对什么做操作」**。`strings` 管字符串，`slices` 管切片，`strconv` 管字符串与数值互转。包边界是数据类型，不是操作种类，也不是数值类型。
2. **函数名是动词或纯名词，不带类型**。`strings.TrimSpace`、`slices.Sort`、`strconv.Atoi`。名字里出现 `Int`/`String` 就是信号：这要么该被泛型消掉，要么本来就不该是独立函数。
3. **不转发，不包装语言运算符**。`slices` 不提供 `slices.Len`（`len` 是语言内建），不提供 `slices.Max` 的 `int` 专版。`strconv.Atoi` 是确有独立语义的转换，不是 `+` 的别名。
4. **一物一名，全库唯一**。Go 有包限定调用，`strings.Index` 与 `slices.Index` 同名不冲突，所以「一物一名」不会被包边界打乱。

判据落地成一条可执行的自检：**导出名里出现类型后缀、与另一个包的导出名重名、或者函数体只有一行转调别的包 —— 三者中任一成立，这个函数就该删或该改名**。

## 2. 现状：把「包」拆成了「类型后缀函数族」

迁移前 `stdlib/` 五个包共 **171** 个 `pub fn`：`core` 55、`array` 17、`option` 6、`result` 10、`test` 83。

迁移已落地（2026-11-30）：五包现共 **69** 个 `pub fn`（本文 §3 的 55 个目标函数 + `array` 后来新增的 13 个 `vec_*` + `result` 的 `or_ok`、`option` 的 `is_some`/`is_none` 等按表实现后的实际数目，逐包见 §3 各表）。

四条判据每条都被违反过：

| 判据 | 现状 | 例 |
| --- | --- | --- |
| 名字不带类型 | `core` 55 个里 55 个都带 `_int`/`_ints`/`_bool`/`_bools` | `max_int`、`sum_ints`、`all_bools` |
| 不转发 | `array` 17 个里 8 个只转调 `core` | `sum_int_array` → `sum_ints` |
| 不包装运算符 | `core` 有 9 个布尔 wrapper | `not_bool`、`and_bool`、`xor_bool` |
| 一物一名 | 同一个 `max` 被拆成 `max_int`（两参）与 `max_ints`（数组） | 见 §6「不能重载」（2026-11-30 起同名自由函数重载已可用，拆分不再必要，迁移待做） |

`core` 内部还有三处纯别名：`lower_bound_int`/`upper_bound_int` 与 `min_int`/`max_int` 等价，`range_span_int` 与 `abs_diff_int` 等价，`*_bounds_*` 与把两个边界先排序再调 `*_range_*` 等价。`median_ints` 内联了 12 行冒泡排序 —— 排序属于 `array`，不属于数值。

`test` 的 83 个里 **77 个是 `expect_<core 或 array 函数名>` 的转发**，剩下 6 个是真断言。它的前 54 行是 `use std.core.*` 的重导出。

## 3. 目标 API 表

五包 **56** 个导出函数（含 `result` 的 `or_ok`），净删 **115**。叠加后加的 `array` 13 个 `vec_*` 后是 184 → **69**，同样净删 **115**。

### `std.core`：55 → 16

职责收窄为「标量与数值数组的算术与比较」，不做数组结构操作（那归 `array`），不做断言（归 `test`）。

| 函数 | 签名 | 作用 | 对应今天的函数 | 新能力 |
| --- | --- | --- | --- | --- |
| `abs` | `(Int) -> Int` | 绝对值 | `abs_int` | 无 |
| `min` | `(Int, Int) -> Int` | 两值较小者 | `min_int`（兼 `lower_bound_int`） | 无 |
| `max` | `(Int, Int) -> Int` | 两值较大者 | `max_int`（兼 `upper_bound_int`） | 无 |
| `clamp` | `(Int, Int, Int) -> Int` | 截到闭区间 | `clamp_int`（兼 `clamp_min_int`/`clamp_max_int`/`clamp_bounds_int`） | 无 |
| `sign` | `(Int) -> Int` | -1 / 0 / 1 | `sign_int` | 无 |
| `compare` | `(Int, Int) -> Int` | 三路比较 | `compare_int` | 无 |
| `diff` | `(Int, Int) -> Int` | 无符号差 | `abs_diff_int`（兼 `range_span_int`） | 无 |
| `distance` | `(Int, Int, Int) -> Int` | 到区间距离，区间内为 0 | `distance_to_range_int`（兼 `distance_to_bounds_int`） | 无 |
| `div` | `(Int, Int) -> (Int, Bool)` | 商 + 是否可除 | `quotient_or_zero_int` | 无（元组解构已有） |
| `rem` | `(Int, Int) -> (Int, Bool)` | 余 + 是否可除 | `remainder_or_zero_int` | 无 |
| `sum` | `[Int; N] -> Int` | 求和 | `sum_ints` | 无 |
| `product` | `[Int; N] -> Int` | 连乘 | `product_ints` | 无 |
| `average` | `[Int; N] -> Int` | 均值（`N == 0` 回 0） | `average_ints` | 无 |
| `min_of` | `[Int; N] -> Int` | 最小元素 | `min_ints` | 无 |
| `max_of` | `[Int; N] -> Int` | 最大元素 | `max_ints` | 无 |
| `median` | `[Int; N] -> Int` | 中位数（内部做原地交换，不跨包调 `array`） | `median_ints` | 无 |

删除 39 个：`*_bounds_*` 5 个、`lower_bound`/`upper_bound`/`range_span`/`abs_diff` 4 个、`is_*` 谓词 16 个、`in_*`/`is_outside_*` 6 个、`is_ascending/descending` 4 个、布尔 wrapper 9 个。`is_*` 全部可由调用方一行写出（`value % 2 == 0`、`value > 0`），布尔 wrapper 全部是运算符别名。

```ql
use core.abs as abs
use core.average as average
use core.clamp as clamp
use core.div as div
use core.median as median
use core.min_of as min_of

fn main() -> Int {
    let deviation = abs(0 - 12)
    let bounded = clamp(deviation, 0, 10)
    let coldest = min_of([4, 0 - 3, 9])
    let middle = median([7, 1, 3])
    let typical = average([2, 4, 6])
    let (share, split) = div(bounded, 4)
    if split {
        return share + coldest + middle + typical
    }
    return 0
}
```

`div` 用 `(Int, Bool)` 而不是 `Option[Int]`：解释器返回值是二元组，`(Int, Bool)` 的失败值 0 是确定的商 0，不是需要标记的缺省。

> **订正（2026-12-01）**：`(Int, Bool)` 不再是目标形态。除数为 0 时**商不存在**，所以 `std.core.div`/`rem` 的目标面是 `Option[Int]`；规则与逐包迁移表在 [标准库 API 规则](stdlib-api.md) 的§2 规则 5 与 §2.3。下方签名仍描述**今天**的实现。

### `std.array`：17 → 12（另加 13 个 `vec_*` 与 `Vec[T]`）

职责是「任意元素类型的切片结构操作」，与 `core` 的分界是：**结构归 `array`，算术归 `core`**。

| 函数 | 签名 | 作用 | 对应今天的函数 | 新能力 |
| --- | --- | --- | --- | --- |
| `len` | `[T; N] -> Int` | 长度 | `len_array` | 无 |
| `is_empty` | `[T; N] -> Bool` | 是否空 | 无 | 无 |
| `at` | `[T; N], Int -> Option[T]` | 越界安全索引 | `at_array_or`（签名改） | 无 |
| `first_or` | `[T; N], T -> T` | 首元素或回退值 | `first_array`（加回退值） | 无 |
| `last_or` | `[T; N], T -> T` | 末元素或回退值 | `last_array`（加回退值） | 无 |
| `contains` | `[T; N], T -> Bool` | 是否含该值 | `contains_array` | 无 |
| `index_of` | `[T; N], T -> Int` | 首次下标，无则 -1 | 无 | 无 |
| `count` | `[T; N], T -> Int` | 出现次数 | `count_array` | 无 |
| `any` | `[T; N], (T) -> Bool -> Bool` | 任一满足 | `any_bool_array`（泛型化） | 无（函数类型可用） |
| `all` | `[T; N], (T) -> Bool -> Bool` | 全部满足 | `all_bool_array`（泛型化） | 无 |
| `reverse` | `[T; N] -> [T; N]` | 反转 | `reverse_array` | 无 |
| `sort` | `[T; N], (T, T) -> Bool -> [T; N]` | 按比较器排序 | 无（`median_ints` 里那份冒泡的内联版） | 无（函数类型可用） |

删除 12 个：`first_array`/`last_array`（并入 `first_or`/`last_or`）、`count_mismatches_array`（`assert_eq` 的重复计数不该在库里）、`repeat_array`（`[value; N]` 是字面量语法）、`sum_int_array`/`product_int_array`/`average_int_array`/`max_int_array`/`min_int_array` 五个纯转发（数值归 `core`）、`all_bool_array`/`any_bool_array`/`none_bool_array`（布尔数组谓词，用 `any`/`all` 加一个 `(Bool) -> Bool` 即可）。`at` 由 `(values, index, fallback) -> T` 改为 `(values, index) -> Option[T]`：三参版本无法区分「值是 fallback」与「命中了等于 fallback 的值」。

```ql
use array.at as at
use array.contains as contains
use array.first_or as first_or
use array.index_of as index_of
use array.is_empty as is_empty
use array.last_or as last_or
use array.len as len
use array.reverse as reverse
use array.sort as sort
use option.Option as Option
use option.unwrap_or as unwrap_or

fn ascending(left: Int, right: Int) -> Bool {
    return left < right
}

fn main() -> Int {
    let sizes = [3, 1, 2]
    let sorted = sort(sizes, ascending)
    let flipped = reverse(sorted)
    let middle = unwrap_or(at(flipped, 1), 0)
    let missing = unwrap_or(at(flipped, 9), 0 - 1)
    let empty: [Int; 0] = []
    let empty_first = unwrap_or(at(empty, 0), 0 - 2)
    if is_empty(empty) {
        if contains(flipped, 2) {
            return first_or(flipped, 0) + last_or(flipped, 0) + middle + missing + empty_first
        }
    }
    return len(flipped) + index_of(flipped, 2)
}
```

`sort` 收 `(T, T) -> Bool` 比较器，所以一个函数同时服务 `Int` 与 `String` —— 这是「不把类型塞进名字」在 Qlang 上现在就能做到的形态（见 §6）。`at` 在 `[T; 0]` 上返回 `Option.None` 而不是编译器报下标越界，是它相对三参版本的第二个好处。

### `std.option`：6 → 10

| 函数 | 签名 | 作用 | 对应今天的函数 | 新能力 |
| --- | --- | --- | --- | --- |
| `is_some` | `Option[T] -> Bool` | 是否为 `Some` | `is_some` | 无 |
| `is_none` | `Option[T] -> Bool` | 是否为 `None` | `is_none` | 无 |
| `unwrap_or` | `Option[T], T -> T` | 取值或回退 | `unwrap_or` | 无 |
| `unwrap` | `Option[T] -> T` | 取值，`None` 直接退出进程 | 无 | 无（`extern "c" fn exit(code: Int) -> Never` + `fn halt[T](code, value) -> Never`） |
| `expect` | `Option[T], Int -> T` | 取值，`None` 以给定退出码退出 | 无 | 同上 |
| `map` | `Option[T], (T) -> T -> Option[T]` | 值上映射 | 无 | 跨包泛型桥接（`T` 在实参里可推；只在返回类型里时须调用点标注） |
| `and_then` | `Option[T], (T) -> Option[T] -> Option[T]` | 链式 | 无 | 同上 |
| `filter` | `Option[T], (T) -> Bool -> Option[T]` | 谓词保留 | 无 | 无（函数类型可用） |
| `or` | `Option[T], Option[T] -> Option[T]` | 取首个 `Some` | `or_option`（改名） | 无 |
| `flatten` | `Option[Option[T]] -> Option[T]` | 压平一层 | 无 | 无 |

删除构造器函数 `some`/`none_option`（构造用 `Option.Some(v)`/`Option.None`），`or_option` 改名 `or`。新增 `map`/`and_then`/`filter`/`flatten`/`unwrap`/`expect` 六个。

`unwrap` 与 `expect` 的实现依赖 `extern "c" fn exit(code: Int)` 加一个自递归的 `halt` 助手把「必然不返回」表达出来：

```ql
extern "c" fn exit(code: Int)

fn halt[T](code: Int, value: Option[T]) -> T {
    exit(code);
    return match value {
        Option.Some(inner) => inner,
        Option.None => halt(code, value),
    }
}
```

`map`/`and_then` 的变换函数写成 `(T) -> T` 而不是 `(T) -> U`，代价是 `Option[Int] -> Option[String]` 这类映射只能由调用方自己写 `match`。**2026-12-02 复核**：跨包泛型桥今天的边界不是「调用点没标注就失败」，而是「每个类型参数都要能被推出来」——类型参数出现在**实参类型**里时从实参推，调用点不用标注（`target\docs-generic\probe\fin\f2`：`let mapped = opt_map(probe(1), bump)` 未标注，`ql run` exit 42）；类型参数**只在返回类型**里时（`vec_new` 的 `T`、`map_to` 的 `U`），调用点必须用标注把它钉住（同目录 `f3`：`let vector = vec_new(4)` exit 1，报「cannot synthesize direct dependency public function bridge for generic function」并点名 `vec_new`；`f4`：`let vector: Vec[Int] = vec_new(4)` exit 42）。所以要不要把 `map` 放宽成 `(T) -> U` 不是「桥做不做得到」：`(T) -> U` 的实现在标注的调用点已经能桥（`probe\depmap` 的 `pub fn map_to[T, U](value: Option[T], transform: (T) -> U) -> Option[U]`；`f6`：`let mapped: Option[String] = map_to(make(1), to_text)` exit 42；`f10`：把 `(Int) -> String` 先绑成带标注的 `let` 再传，exit 42），代价是**每个**调用点都得标注（`f5` 同源码不标注 exit 1）。`(T) -> T` 是把这个标注负担推给库，换调用点清爽。

```ql
use option.Option as Option
use option.and_then as and_then
use option.filter as filter
use option.map as map
use option.unwrap_or as unwrap_or

fn parse_digit(value: Int) -> Option[Int] {
    if value >= 0 {
        if value <= 9 {
            return Option.Some(value)
        }
    }
    return Option.None
}

fn double(value: Int) -> Int {
    return value * 2
}

fn is_large(value: Int) -> Bool {
    return value > 10
}

fn main() -> Int {
    let parsed = parse_digit(7)
    let doubled: Option[Int] = map(parsed, double)
    let large: Option[Int] = filter(doubled, is_large)
    let chained: Option[Int] = and_then(parsed, parse_digit)
    let fallback: Option[Int] = Option.None
    return unwrap_or(chained, 0) + unwrap_or(large, 0) + unwrap_or(parsed, 0) + unwrap_or(fallback, 0)
}
```

### `std.result`：10 → 12

| 函数 | 签名 | 作用 | 对应今天的函数 | 新能力 |
| --- | --- | --- | --- | --- |
| `is_ok` | `Result[T, E] -> Bool` | 是否 `Ok` | `is_ok` | 无 |
| `is_err` | `Result[T, E] -> Bool` | 是否 `Err` | `is_err` | 无 |
| `unwrap_ok_or` | `Result[T, E], T -> T` | 取值或回退 | `unwrap_result_or`（改名） | 无 |
| `unwrap_ok` | `Result[T, E] -> T` | 取值，`Err` 直接退出进程 | 无 | 无（`extern "c" fn exit(code: Int) -> Never` + `fn halt[T, E](code, value) -> Never`） |
| `expect_ok` | `Result[T, E], Int -> T` | 取值，`Err` 以给定退出码退出 | 无 | 同上 |
| `map_ok` | `Result[T, Int], (T) -> T -> Result[T, Int]` | 成功侧映射 | 无 | 跨包泛型桥接（受限） |
| `map_err` | `Result[T, E], (E) -> E -> Result[T, E]` | 失败侧映射 | `error_or`（语义改） | 跨包泛型桥接（受限） |
| `and_then_ok` | `Result[T, Int], (T) -> Result[T, Int] -> Result[T, Int]` | 成功侧链式 | 无 | 同上 |
| `or_ok` | `Result[T, E], Result[T, E] -> Result[T, E]` | 首个 `Ok` | `or_result`（改名） | 无 |
| `ok_or` | `Option[T], E -> Result[T, E]` | `Option` 转 `Result` | `ok_or` | 无 |
| `to_option` | `Result[T, E] -> Option[T]` | 留成功侧 | `to_option` | 无 |
| `error_to_option` | `Result[T, E] -> Option[E]` | 留失败侧 | `error_to_option` | 无 |

删除构造器 `ok`/`err`（用 `Result.Ok`/`Result.Err`），`or_result` 改名 `or_ok`，`error_or` 由 `error_to_option` 取代。新增 `map_ok`/`map_err`/`and_then_ok`/`unwrap_ok`/`expect_ok`。

`map`/`and_then` 加 `_ok` 后缀、错误类型钉在 `Int`，是被两条运行时限制逼出来的（§6）：跨包同名导出冲突禁止 `option.map` 与 `result.map` 并存于同一依赖图，泛型桥接又只接受「实参推得出、或调用点标注了」的类型参数——`map` 的 `(T) -> T` 让 `T` 从实参就定了，调用点因此不用标注（2026-12-02 实测 `target\docs-generic\probe\fin\f2` exit 42）。`_ok` 后缀在这里不是类型后缀，而是「成功侧」的方向标记，和 `map_err` 成对。

```ql
use option.Option as Option
use result.Result as Result
use result.and_then_ok as and_then_ok
use result.is_ok as is_ok
use result.map_err as map_err
use result.map_ok as map_ok
use result.unwrap_ok_or as unwrap_ok_or

fn halve(value: Int) -> Result[Int, Int] {
    if value % 2 == 0 {
        return Result.Ok(value / 2)
    }
    return Result.Err(13)
}

fn double(value: Int) -> Int {
    return value * 2
}

fn relabel(code: Int) -> Int {
    return code + 1
}

fn main() -> Int {
    let start = halve(8)
    let doubled: Result[Int, Int] = map_ok(start, double)
    let chained: Result[Int, Int] = and_then_ok(doubled, halve)
    let relabelled: Result[Int, Int] = map_err(halve(7), relabel)
    let recovered = unwrap_ok_or(relabelled, 0)
    if is_ok(chained) {
        return recovered + unwrap_ok_or(chained, 0)
    }
    return 0
}
```

### `std.test`：83 → 6

| 函数 | 签名 | 作用 | 对应今天的函数 | 新能力 |
| --- | --- | --- | --- | --- |
| `assert_eq` | `T, T -> Int` | 相等则 0，否则 1 | `expect_eq`（改名，兼 77 个 `expect_*` 转发） | 聚合 `==`（见 §6 第 3 条） |
| `assert_ne` | `T, T -> Int` | 不等则 0，否则 1 | `expect_ne`（改名） | 同上 |
| `assert_some` | `Option[T] -> Int` | `Some` 则 0 | `expect_option_some` | 无 |
| `assert_none` | `Option[T] -> Int` | `None` 则 0 | `expect_option_none` | 无 |
| `assert_ok` | `Result[T, E] -> Int` | `Ok` 则 0 | `expect_result_ok` | 无 |
| `assert_err` | `Result[T, E] -> Int` | `Err` 则 0 | `expect_result_err` | 无 |

删 77 个。原 `expect_<x>` 转发族全部消失：断言只回答「这个谓词成不成立」，不回答「`core.max_int(a, b) == c` 成不成立」—— 后者是 `assert_eq(max(a, b), c)`。前缀由 `expect_` 改为 `assert_`，因为 `expect` 已经是 `option`/`result` 的「取值失败即退出」，两者同名会跨包冲突。`merge_statuses` 不是断言（它把状态加和），移出断言包。

```ql
use array.at as at
use array.len as len
use option.Option as Option
use result.Result as Result
use test.assert_eq as assert_eq
use test.assert_err as assert_err
use test.assert_none as assert_none
use test.assert_some as assert_some

fn total(values: [Int; 3]) -> Int {
    return values[0] + values[1] + values[2]
}

fn main() -> Int {
    let scores = [4, 5, 6]
    if assert_eq(len(scores), 3) != 0 { return 1 }
    if assert_eq(total(scores), 15) != 0 { return 2 }
    let missing: Option[Int] = at(scores, 9)
    if assert_none(missing) != 0 { return 3 }
    let present: Option[Int] = at(scores, 0)
    if assert_some(present) != 0 { return 4 }
    let failure: Result[Int, Int] = Result.Err(9)
    if assert_err(failure) != 0 { return 5 }
    return 0
}
```

`assert_eq` 对数组和枚举**目前只在 `ql check` 阶段通过，`ql build` 会拒绝**（§6），所以断言数组相等要用 `assert_eq(array.len(a), array.len(b))` 加逐元素断言，直到结构相等性落地。

### 汇总

| 包 | 原 | 现 | 净变化 |
| --- | --- | --- | --- |
| `std.core` | 55 | 16 | -39 |
| `std.array` | 17 | 12（+13 个 `vec_*`） | -5 |
| `std.option` | 6 | 10 | +4 |
| `std.result` | 10 | 12 | +2 |
| `std.test` | 83 | 6 | -77 |
| 合计 | 171 | 69 | **-102** |

`std.array` 的 13 个 `vec_*` 与 `Vec[T]` 是在本文成稿后新增的堆容器层，不在 §3 表内；上表「现」列计入它们后 `std.array` 实际是 25 个 `pub fn`，五包合计 69。迁移完成后的实测（2026-11-30）：`ql test stdlib` 6 passed / 0 failed、`ql project emit-interface --check stdlib` 6 个 `ok interface`。**这两个数已被包数扩张取代，订正（2026-12-01）**：HEAD `61fbcbf4` 上 `ql test stdlib` 是 **11 passed / 0 failed**、`ql project emit-interface --check stdlib` 是 **11 个 `ok interface`**（`target/api-audit/report.md` 的基线实测）。**另注**：同一份文档 §7 原写 `6 passed / 6 ok interface`，与它自己的 `:443` 的 11 个 `ok interface` 互相矛盾；11 是正确值。

## 4. 命名规则

按优先级适用，先满足先命中：

1. **动词开头表操作，名词表取值**。`sort`/`reverse`/`contains`/`count` 是动词；`len`/`first`/`last` 是名词。`is_`/`has_`/`in_` 只用于返回 `Bool` 的谓词。
2. **不出现类型名**。`_int`/`_ints`/`_bool`/`_bools`/`_array`/`_string` 一律禁止。类型差异由泛型参数或函数类型承担；承担不了时先看第 3 条。
3. **一物一名，全库唯一**。跨包也不能重名 —— 当前工具链在 `ql run` 阶段报 `found conflicting direct dependency public function imports for <name>`，而两个包都是同一个程序的直接依赖时几乎必然重名。因此：`option` 与 `result` 的映射族用 `map`/`map_ok`、`and_then`/`and_then_ok` 区分方向，取值族用 `unwrap_or`/`unwrap_ok_or` 区分容器。
4. **同族后缀表示方向或变体，不表示类型**。`_ok`/`_err` 表成功侧/失败侧，`_or` 表「带回退值」，`_of` 表「作用于集合求一个标量」（`min_of`/`max_of`）。
5. **构造走枚举变体，不走函数**。`Option.Some(v)`/`Option.None`/`Result.Ok(v)`/`Result.Err(e)`。只有需要类型推断帮助时才留构造器函数。
6. **一个函数只做一件事，不做跨包转调**。函数体只有一行且是调另一个包的导出函数 —— 删掉调用方直接调那个包。
7. **不包装语言运算符**。`==`/`!=`/`&&`/`||`/`!` 不提供库函数版本；`+`/`-`/`*` 只在有额外语义时（饱和、越界检查、容错）才进库。

## 5. 迁移

### 三个方案

| 方案 | 做法 | 代价 | 风险 |
| --- | --- | --- | --- |
| A 一次性重写 | 一个提交里改完五个包与全部 13 个调用文件 | 单次改动 171 → 55，diff 大 | 中途无法验证；`ql test stdlib` 与 `.qi` 一致性只能在末尾一次性对齐，出问题时难定位 |
| B 分层替换（推荐） | 按「叶子 → 主干」分三次：先 `std.test`（83→6，它只依赖别人，不影响别人），再 `std.core` + `std.array`，最后 `std.option` + `std.result` | 每次都要临时保留一层旧名 | 每步都能跑 `ql test stdlib` 与 `emit-interface --check`，失败面被切小 |
| C 并行新包 | 新建 `std2.*` 五个包，旧 `std.*` 标为弃用 | 长期两套 API 并存，且工具链没有 `#[deprecated]` | 命名冲突在直接依赖图里立刻暴露（§6 第 5 条），实际做不下去 |

### 推荐：B，三步

**第一步 `std.test` 83 → 6。** 它只被 `examples/starter/tests/smoke.ql` 与各包 `tests/smoke.ql` 使用，改完立刻能跑通 `ql test stdlib`。这一步同时删掉 `test` 里 54 行的 `use std.core.*` 重导出 —— 那 77 个转发正是「名字带类型」的最大来源，先清掉它，后两步的命名空间就不挤了。

**第二步 `std.core` 55 → 16 与 `std.array` 17 → 12。** 两者互相独立，可同批。`core` 的 `median_ints` 内联排序改为调用 `array` 的等价逻辑，于是 `core` 需要新增对 `array` 的依赖 —— 这与现有依赖方向（`array` 依赖 `core`）冲突，是**必须先解掉的环**：把排序留在 `array`，`median` 由「`core` 提供、内部调 `array`」改为「`core` 只提供 `sum`/`min_of`/`max_of`，`median` 归 `array`」。若要求 `median` 留在数值包，则第二步要拆成 2a（`array` 先做，`core` 后做）。

**第三步 `std.option` 6 → 10 与 `std.result` 10 → 11。** 新增的 `map`/`and_then`/`unwrap`/`expect` 依赖 §6 里 `extern "c" fn exit` 的写法；`result` 的 `_ok` 后缀必须与 `option` 的裸名同时落地，否则第三步结束时直接依赖图里仍有同名冲突。

### 每一步的验收

- `ql test stdlib` 必须是 `6 passed; 0 failed`（**这是五包时代（2026-11-30）的验收值，今天的实测值是 11 passed / 0 failed**，见 §3 末的订正与 §7；`stdlib/README.md` 当时写的 5/1 也已过期）。
- `ql project emit-interface --check stdlib` 必须 6 个 `ok interface`（`std.core`/`std.option`/`std.result`/`std.array`/`std.test`/`stdlib.starter`）——**同上，五包时代的验收值；HEAD `61fbcbf4` 是 11 个包、11 个 `ok interface`**。
- 三步都不动 `stdlib/examples/starter/` 的对外语义：它是 `stdlib` 的唯一「用户视角」样本，两个文件 `src/lib.ql`/`src/main.ql` 与 `tests/smoke.ql` 要在最后一步同步改完。
- 全仓需要同步改写的调用文件只有 13 个：`stdlib/packages/*/src/lib.ql`（5）、`stdlib/packages/*/tests/smoke.ql`（5）、`stdlib/examples/starter/src/{lib,main}.ql` 与 `tests/smoke.ql`（3）。

## 6. 哪些 Go 风格做不到，以及为什么要什么语言能力

下面每条都在当时的 `ql 0.1.0` 上实测过（`target/lead/debug/ql.exe` 是那一轮的构建产物，现已不在仓库里），`check` 与 `run`/`build` 分开验。

**1. 泛型函数不能对类型参数做算术或比较。** 想写一个同时服务 `Int`/`Float` 的 `min`，只能写成 `fn min[T](a: T, b: T) -> T`，正文一旦写 `a < b` 就报：

```
error: comparison operator `<` expects compatible numeric or string operands, found `T` and `T`
```

`a + b` 同样报 `binary operator + expects numeric operands, found T and T`。这就是 `max_int`/`max_ints` 拆成两个名字、`sum_int_array` 与 `sum_ints` 并存的根因 —— **不是有人喜欢加类型后缀，而是不加就编不过**。要 `min`/`max`/`sum` 真正泛型化，语言需要**类型参数上的能力约束**（标量/可加/可比较），而不只是「类型参数」。

**2. 曾不能重载（2026-11-30 起自由函数已支持，方法仍不）。** 这份文档成稿时，同一模块里写 `fn max(Int, Int)` 与 `fn max[N]([Int; N])` 报 ``error: duplicate top-level definition `max```；自 `a93fbf1a feat: allow a function name to be overloaded by parameter types` 起这条**已可用**：两个 `max` 能共存、按实参类型与个数分派（`target\docs-methods2\p57_stdlib_overload_shape.ql` 的 `max(1, 2) + max(values)` `ql check`/`ql build` exit 0、运行 9）。只有签名完全相同时才报，措辞也变了：

```
error: duplicate overload of `max`: parameter types are the same `(Int, Int)`; overloads must differ in parameter types or parameter count
```

所以「一物一名」不再需要为 `max_int`/`max_ints` 的拆分让路：同名多签名这条路已经通了，缺的是包限定调用（第 4、5 条）——Go 正是靠它在 `slices.Max` 与 `math.Max` 之间区分。方法侧（`extend`/`impl` 里的同名方法）**还不支持重载**：同块报 ``duplicate method in extend block``、跨块报 ``ambiguous method `x` on type `T``，见 `docs/design/builtin-methods.md` 的 A.6。迁移后 `arr.first()` 与 `arr.first(predicate)` 这种同名多签名要等那一侧落地。

**3. 数组与枚举的 `==` 在 `check` 通过、在 `build` 被拒。** `fn same[T](l: T, r: T) -> Bool { return l == r }` 配 `same([1, 2], [1, 2])`：`ql check` 回 `ok`，`ql build` 报：

```
error: LLVM IR backend foundation only supports integer, float, bool, or string equality comparisons
```

这条决定了 `std.test` 不能只留 6 个 `assert_eq[T]` 就宣称「断言通用」：它对数组/枚举是**假通过**。要 `assert_eq` 真正可用于聚合值，需要**派生结构相等性（structural equality derive）**，或至少让 `==` 对聚合类型在类型检查阶段报错而不是留到 codegen。

**4. 模块限定调用（`core.max_int(...)`）——2026-12-02 复核后已可用，本条的当年形态如下。** 今天的规则是：`use std.core` 之后写 `core.max(...)` 可用（`ql run` exit 41 的探针）；不起别名写全 `std.core.max(...)` 仍报 `cannot lower unresolved names`；`use <dep> as <alias>` 之后 `<alias>.max(...)` 也可用。当年的形态：`ql check` 回 `ok`，`ql run` 报：

```
error: LLVM IR backend foundation cannot lower unresolved names
```

所以调用方必须 `use core.max_int as max_int` 平铺导入，而平铺导入正是第 5 条冲突的来源。Go 的 `strings.TrimSpace` 风格依赖**包限定调用的 lowering**；缺了它，「一物一名」只能靠全库唯一来保障，`option.map` 与 `result.map` 就不能同名。

**5. 跨包的公开函数名必须全图唯一。** `option` 与 `result` 都导出 `unwrap_or` 时，两个包作为同一程序的直接依赖，`ql run` 报：

```
error: ql run found conflicting direct dependency public function imports for `unwrap_or`
note: conflicting package: `result`
hint: keep direct dependency public function names unique until package-qualified dependency call lowering lands
```

诊断自己写出了出路：**在包限定调用落地前，导出名必须全库唯一**。这是本设计里 `map_ok`/`and_then_ok`/`unwrap_ok_or`/`unwrap_ok`/`expect_ok` 这套 `_ok` 后缀的直接原因 —— 它们是让位给工具链，不是设计偏好。这也是推荐方案 B 而不是 C 的原因之一。

**6. 跨包调用泛型函数的边界是「类型参数能不能推出来」，不是「调用点有没有标注」。** 2026-12-02 复核，旧标题「跨包调用未标注类型的泛型函数会失败」不成立 —— 旧文本的「不标注直接 `opt_map(x, f)` 报错」与「`(T) -> T` 是为了让调用点不必标注」两条都已反过来，只有「实参类型当场推不出来」这一半仍然成立：

- 类型参数出现在**实参类型**里 → 从实参推，调用点不用标注。`fn load(value: Int) -> Result[Int, Int]` + `let ok_flag: Bool = is_ok(load(1))` exit 42（`target\docs-generic\probe\fin\f1`）；`let mapped = opt_map(probe(1), bump)` 完全没有标注也 exit 42（`f2`）；两个类型参数都在实参里同样可推（`probe\depzip` 的 `pub fn second[T, E](first: Option[T], second: Option[E]) -> Option[E]`，`f11`/`f13` exit 42）。
- 类型参数**只在返回类型**里 → 调用点必须标注。`let vector = vec_new(4)` exit 1，报「cannot synthesize direct dependency public function bridge for generic function」+ 点名 `vec_new`，并给 「no call site binds the type parameter `T`: annotate the binding with the generic return type, or pass a value whose type mentions it」（`f3`）；`let vector: Vec[Int] = vec_new(4)` exit 42（`f4`）。
- **实参类型本身推不出来时仍然失败**，这一半旧文本是对的：`is_ok(Result.Ok(1))` exit 1（`f7`）；`let ok: Bool = is_ok(load(1))` 里的 `load` 若来自**别的包**（`use libi.load as load`，`libi` 的 `load` 签名是具体的 `Result[Int, Int]`、不含泛型）也 exit 1（`target\docs-generic\probe\r4`）——**别的包函数的返回值不会把类型信息带进实参推导，本地函数（哪怕是泛型签名之外的普通函数）的会**（`f1`）。所以「先落成带标注的 `let` 再传」仍是稳的写法：`let r: Result[Int, Int] = Result.Ok(1); let ok: Bool = is_ok(r)` exit 42（`f8`）。

诊断与提示仍是 `use a non-generic wrapper with concrete parameter and return types`，`hint: generic function monomorphization is not implemented yet` 也还在（`f3` 的完整四行）。这也解释了 `option.map` 为什么写 `(T) -> T`：不是桥做不到 `(T) -> U`（标注的调用点已可用，`f6`/`f10` exit 42），而是 `(T) -> U` 把标注负担推给**每个**调用点（`f5` exit 1）、`(T) -> T` 时 `T` 从实参就定了。真正还缺的不是把 `(T) -> T` 放宽，而是**只出现在返回类型里的类型参数不标注也能推**：现在的桥只能从实参与标注收替换，收不到就报错；同包泛型函数体本身也还不能 lower（`pub fn map_to[T, U](...)` 写在同一包内 → `LLVM IR backend foundation does not support generic functions yet`，`target\docs-generic\probe\final\d5` exit 1，`crates/ql-codegen-llvm/src/emitter.rs:1127`；旧文本引的是 `:885`，行号已漂移）。

**7. 底类型 `Never` 已落地，`panic`/`abort` 还没有。** 2026-12-02 之前 `fn halt[T](...) -> T` 只能靠 `extern "c" fn exit(Int)` 加自递归表达「必然不返回」，直接声明 `-> Never` 会报 `match arms must produce a consistent type, found Int and Never`，`fn boom() -> Never { loop { } }` 还会把 borrowck 打挂。现在 `Never` 是真正的底类型：`fn halt[T, E](code: Int, value: Result[T, E]) -> Never { exit(code); }` 直接成立，`std.result`/`std.option` 的 `halt` 已按这个形态改写（自递归删掉），`if` 一支返回、另一支调 `halt` 的函数体不再需要回到值的分支。代价是**库作者要把 `exit` 声明成 `-> Never`**：一个没有返回类型的 `extern "c" fn exit(code: Int)` 仍报 ``expected `Never`, found `Void` ``，而 `Never` 作参数或字段类型报 `` `Never` cannot be used as a parameter type `` / `` `Never` cannot be used as a field type ``。`panic`/`abort`/`unreachable` 这些库函数还没有，`?` 的错误路径也仍靠 `return`。

**8. 没有属性系统。** `#[deprecated]`、`#[inline]`、`#[test]` 都不存在，所以方案 C（并行新包 + 弃用标记）在今天的工具链上没有落地形式 —— 旧名无法在编译期提示迁移。

**9. 一些小的、但影响 API 形态的限制。** 空数组下标是编译期错误（`array index 0 is out of bounds for array of length 0`），所以 `at` 不能写成「先取 `values[0]` 再标记失败」，只能返回 `Option`；`let x: Int` 没有初始化器（`expected = after pattern`），所以没有「先声明后分支赋值」的写法；`extern "c"` 两种声明形式都在（`extern "c" fn name(...)` 与 `extern "c" { ... }` 块，2026-12-01 两种各 `ql run` 退出 42 实测，见 §7）；被 `extern` 声明引入的名字在同一模块里若被当作值引用（例如把 `exit` 写进 `halt` 的递归分支外）会报 `unresolved value`，所以 `halt` 必须把 `exit(code)` 放在递归前的语句位置。

### 需要补的语言能力（按对标准库形状的影响排序）

1. **包限定调用在 codegen 落地**（第 4 条）——解掉「全库唯一」的枷锁，`option.map` 与 `result.map` 才能同名，`core.max_int` 才能不靠针平铺导入。**这是唯一一条会让本文表格里若干名字立刻回到「不带后缀」的能力。**
2. **类型参数的能力约束**（第 1 条）——`min`/`max`/`sum`/`abs` 真正泛型化，`_int`/`_ints` 永远不必回来。
3. **返回类型专用的类型参数不标注也能推**（第 6 条）——`vec_new(4)` 不必先写 `let vector: Vec[Int] =`；`map` 从 `(T) -> T` 放宽到 `(T) -> U` 也因此不必给每个调用点加标注。**2026-12-02 复核**：`(T) -> U` 本身在标注的调用点已经能桥（`target\docs-generic\probe\fin\f6` exit 42），剩下的是「不标注也能推」这一条。
4. **发散类型 `Never` 与 `panic`/`unreachable`**（第 7 条）——**底类型 `Never` 已于 2026-12-02 落地**（`exit` 声明 `-> Never`、`halt` 不再自递归）；剩下的部分是 `panic`/`unreachable` 这些库函数与 `?` 错误路径的发散形态。
5. **聚合类型的结构相等性**（第 3 条）——`assert_eq` 对数组/枚举成立，而不再「check 通过、build 失败」。
6. **属性系统**（第 8 条）——给迁移留出弃用通道。
7. **重载**（第 2 条）——**自由函数侧已于 2026-11-30 落地**（`a93fbf1a`），`max_int`/`max_ints` 不再必须拆成两个名字；剩的是方法侧的重载（`extend`/`impl` 里的同名方法，见 `docs/design/builtin-methods.md` 的 A.6）与第 1 条的能力约束：没有「标量/可加/可比较」约束，`min`/`max`/`sum` 仍写不出一个泛型实现，只能靠同名多签名各写一份。

## 7. 已落地的 C-ABI 层：`std.string` / `std.memory` / `std.io`

前六节讲的是五个 Go 风格包（标量、数组、可选、结果、断言）的形状。本节的三个包不是同类东西：它们的职责是**通过 C ABI 拿到语言本身还没有的能力**——堆、被释放的字节、文件。三个包全部用 Qlang 写成，只靠 `extern "c"` 声明与裸指针，**没有改编译器一行**。

判定：`ql 0.1.0`，`target/debug/ql.exe`，HEAD `61fbcbf4`，测量时间 2026-12-01。**订正记录**：本节初稿写“HEAD `de441c76`、sha256 `936F2232…F317`”——HEAD 已前进到 `61fbcbf4`，那个 sha256 属于当时那个 `ql.exe`，今天不可复算（同一 commit 也可能因构建环境不同而不同），所以已删；本节下面的行数/函数数按 `target/api-audit/stdlib-head/`（`git archive HEAD stdlib` 的快照）重测，命令见下表后的订正段。

| 包 | `src/lib.ql` | `pub fn` | `extern "c"` 声明 | `tests/smoke.ql` |
| --- | --- | --- | --- | --- |
| `std.string` | **623** 行 | 22 | 2（`malloc`、`memcpy`） | **360** 行 |
| `std.memory` | **288** 行 | 29 | 7（`malloc`、`calloc`、`realloc`、`free`、`memset`、`memcpy`、`memmove`） | **264** 行 |
| `std.io` | **635** 行 | **11 自由函数 + 6 个 `File` 方法 = 17** | **14**（`_wfopen`、`fwrite`、`fread`、`fclose`、`_fseeki64`、`_ftelli64`、`_wremove`、`_wrename`、`_wmkdir`、`_wrmdir`、`_waccess`、`MultiByteToWideChar`、`malloc`、`free`） | **635** 行 |

**这一行表的订正（2026-12-01，按 HEAD 快照逐条实测）**：旧值 `std.string` 565 行 / smoke 352 行、`std.memory` 236/249、`std.io` 478 行 / 13 个 `pub fn` / 13 个 extern / smoke 332 行**全部对不上 HEAD**。实测命令：`(Get-Content <pkg>\src\lib.ql).Count`、`(Select-String -Path <pkg>\src\lib.ql -Pattern '^pub fn ').Count`、`(Select-String -Path <pkg>\src\lib.ql -Pattern '^\s+fn [a-z_0-9]+\(').Count`、`(Get-Content <pkg>\tests\smoke.ql).Count`。`std.io` 的 13→11 与“6 个方法”是两件事：函数数变了（`append_file`/`create_file`/`file_size`/`read_all` 这一代已不在，见下 §`std.io` 节），而且面已按 [stdlib-api.md §3.1](stdlib-api.md) 迁到 `File` 方法。

规模命令：`(Get-Content stdlib/packages/<pkg>/src/lib.ql).Count`、`(Select-String -Path ... -Pattern '^pub fn ').Count`、`(Select-String -Path ... -Pattern '^\s{4}fn [a-z_0-9]+\(').Count`。HEAD 快照现况（`stdlib/qlang.toml` 十个 std 包加 `examples/starter`）：`ql test stdlib` **11 passed / 0 failed**、`ql project emit-interface --check stdlib` **11 个 `ok interface`**、`ql check stdlib` 退出 0；十包合计 **159** 个 `pub fn`（**152 个自由函数 + 7 个类型上的方法**，`^pub fn ` 与 `^    pub fn ` 分别计数相加）。**旧值 155 无法从表里复算**：逐包自由函数相加是 152，155 与 13 是同一处旧口径的残留。**订正（2026-12-01）**：这些绿度是在 HEAD 快照（`target/api-audit/stdlib-head/`）上测的；当时工作树另有会话在改 `stdlib/packages/io`，工作树上 `ql test stdlib` 为 exit 1（`io/src/lib.ql:784:12: the destructor drop cannot be called; it runs automatically when the value leaves scope`），与本节的数字无关。

### `std.string`：按字节，不按字符

`String` 的 ABI 是 `{ ptr, i64 }`（字节指针 + 字节长度，见 [当前支持基线](/roadmap/current-supported-surface) 的「`String` 是只读视图」条）。`std.string` 不下探 UTF-8：**所有下标与长度都是字节**。实测（下面 `.ql` 与本节末示例同法构建，程序退出码 42）：

| 调用 | 结果 | 说明 |
| --- | --- | --- |
| `len("abc")` | `3` | ASCII 上字节数等于字符数 |
| `len("你好")` | `6` | 两个三字节码位，**不是** `2` |
| `byte_at("你好", 0)` | `228` | `U+4F60` 的 UTF-8 首字节 `0xE4` |
| `byte_at("abc", 3)` | `-1` | 越界；字节值域 `0..=255`，`-1` 不会被真实字节撞上 |
| `slice("你好", 0, 1)` | 长度 `1` | **切断了 UTF-8 序列**，`slice` 不报错也不回退 |
| `index_of("你好", "好")` | `3` | 返回值是**字节**偏移 |
| `index_of("abc", "")` | `0` | 空针从 0 处匹配 |
| `last_index_of("abc", "")` | `3` | 空针的最后一处在末尾，与 `index_of` 的 0 对称 |
| `slice("abc", 1, 99)` | 长度 `2` | 两端夹到范围内 |
| `slice("abc", 2, 1)` | 长度 `0` | 反向区间给空串 |

三路比较叫 **`order`，不叫 `compare`**：`std.core` 已经有 `compare(Int, Int)`，而跨包直接依赖的公开函数导入是**按原始符号名**判重的（`crates/ql-cli/src/dependency_bridge_public_function_errors.rs:31-40` 的 `DependencyConflict` 分支），两个包同时进依赖图就在 `ql run` 阶段报错。`order` 是字典序折成 `-1`/`0`/`1`，调用方只该依赖符号。**订正（2026-12-01）**：这段说“判重按原始符号名、`use … as` 不救”**只对类型成立，对函数不成立**——两个包各用不同别名导入同名函数（`use std.array.len as array_len` + `use std.string.len as string_len`）实测 **exit 5 通过**（`target/api-audit/probe/q25-name-collision`）；裸名导入才报 `found conflicting direct dependency public function imports for `len``（`q26-collide-bare`）。

分配：`concat`/`slice`/`repeat`/`trim`/`to_upper`/`to_lower`/`join`/`join_tail`/`join_two`/`replace`/`split_into` 的每个结果都是**新分配的一块 `malloc` 内存**，由调用方拥有。**订正（2026-12-01）**：旧句“语言没有析构函数”**已过时**——`impl Drop for X` 在包内已实现并真跑（`target/api-audit/c01-drop-runs` exit 7、`c06-drop-insidelib` exit 9），跨包 Drop glue 已于 2026-12-01 晚由 `60824e8c` 落地（`target/drop-crosspkg/probe/verify` 实测；`std.io` 的 `File` 在 2026-12-02 已用它，见 [destructors.md 第十节](destructors.md)）。但这条对本节**结论没变**：`String` 是唯一的析构豁免（`docs/design/destructors.md` 第七节：`String` 保持可复制、永不析构），所以**这一层返回的 `String` 仍不会被自动释放**，也没有把外来块的所有权转出去的形式，**库不释放、也不能释放**——`std.memory` 的 `release_bytes` 或 `std.io` 的 `free_string` 仍是调用方的责任。

### `std.memory`：分配原语

七个 `*_bytes` 是非泛型薄封装，状态一律用 `Int` 返回（`0` 成功），不是 `Bool` 也不是 `Option`：

| 函数 | 签名 | 作用 |
| --- | --- | --- |
| `alloc_bytes` | `(Int) -> *mut U8` | `malloc` |
| `alloc_zeroed_bytes` | `(Int, Int) -> *mut U8` | `calloc(count, bytes)` |
| `realloc_bytes` | `(*mut U8, Int) -> *mut U8` | `realloc` |
| `release_bytes` | `(*mut U8) -> Int` | `free`，回 0 |
| `zero_bytes` / `copy_bytes` / `move_bytes` | `(*mut U8, ..., Int) -> Int` | `memset` / `memcpy` / `memmove`，回 0 |

没有 `sizeof`，所以元素大小由**见证指针**算：`type_size[T](witness: *mut T) -> Int` 做 `(witness + 1) as Int - witness as Int`。实测 `type_size` 配 `*mut Int` 得 `8`、配 `*mut U8` 得 `1`。泛型入口 `alloc[T]`/`alloc_zeroed[T]`/`realloc_typed[T]` 都用这条算字节数；`at`/`read`/`write`/`get`/`set`/`fill`/`swap`/`release` 是类型化的指针操作；`Box[T]` 与 `Block` 是两个 `pub struct`（`box_new`/`box_get`/`box_set`/`box_pointer`/`box_release`，`block_new`/`block_address`/`block_size`/`block_is_empty`/`block_release`）。`block_is_empty` 看的是**地址为 `none`**，不是 `size == 0`。

跨包用这层有一条实测限制：泛型函数体是**照源码复制**进消费包的，复制体既不带本包的 `extern "c"` 块，也解析不到本包自己的非泛型 helper。所以调用 `box_new`/`release`/`alloc`/`alloc_zeroed`/`realloc_typed`/`box_release` 这类**体内要调 helper 的泛型函数**时，消费方必须**同时 import 它用到的具体 helper**（`alloc_bytes`/`alloc_zeroed_bytes`/`realloc_bytes`/`release_bytes`），否则 `ql run` 报 `unresolved value `alloc_bytes`` 之类。只做指针算术的几个（`type_size`/`read`/`write`/`at`/`get`/`set`/`fill`/`swap`/`box_get`/`box_set`/`box_pointer`）不需要。这条与 `std.array` 的 `vec_alloc`/`vec_release` 同源。

### `std.io`：文件

读写走 C 的 `stdio`，`Int` 失败约定是 **`-1` 失败、`0` 成功**（写入类返回**写入字节数**，读类返回**读到的字节数**）。

迁移中（2026-12-01，现状按 2026-12-02 订正）：这一层的 `-1` 只在 `extern "c"` 声明与包内 helper 里合法；`std.io` 的**公共面**已迁到 `File` 方法 + `OpenMode`/`SeekFrom` 枚举（`stdlib/packages/io/src/lib.ql:69`/`:76`），但**没有**换成 `Result[T, IoError]`——**`IoError` 在 HEAD 不存在**（`Select-String 'IoError'` 在 `stdlib/packages/*/src/lib.ql` 0 命中），io 的公共面一个 `Result` 都不返回，仍是 `Int` 状态码（`-1` 失败 / 0 成功）。`Result[T, IoError]` 是**提案**，目标形态与逐包表在 [stdlib-api.md §2.3](stdlib-api.md)。下面的表是 `-1` 随机可见的那一层。**2026-12-02 订正**：公共面这一个月里换过一次形状——`open` 现在回 `File`，但 `File` 是**拥有者**（带 `impl Drop`、不可复制，只有 `close(move self)` 与 `view(var self) -> FileHandle`），六个文件动作在可复制的 `FileHandle` 上，用 `file.handle.is_open()` / `file.handle.read(...)` 调用。所以下表里“`close_file` 与 `File.close()` 同体”要读成“`close_file`、`File.close`、以及 `File` 的析构，走同一个私有 `release_record`”。

**为什么这一层的 `-1` 会咬人（2026-12-01 实测；2026-12-02 逐条复测）**：①它会被当成**进程退出码**传出去——`string.index_of("abc", "z")` 回 `-1`，`ql run` 于是 exit **-1**（`target/api-audit/probe/q11-string-index-of`；**2026-12-02 复测仍成立**，`target/doc-io/probe/io-sentinel` exit -1）；②`open` 对打开失败的路径**仍回一个 `File`**，错误要等到后面某个 `write` 才以 `-1` 出现（`q15-io-open` exit 0；**2026-12-02 复测**：`target/doc-io/probe/io-failed-open` 打开一个不存在的目录后 `file.handle.is_open()` 为 false、`ql run` exit 42，说明失败**现在可以当场看出来**，不必等到 `write`，但 `open` 本身仍然不报错、也不返回 `Result`）；③**已不成立（2026-12-02）**：旧版此处写“`File` 在 HEAD **没有 `impl Drop`**，写 10000 字节后忘了 `close`、在同一进程里读回只有 **8192** 字节”——`impl Drop for File` 已随 `c35b615c` 落地，**忘 `close` 也会真的落盘**：`target/lead/probe/io-close` 写 10000 字节、全程不调 `close`，`ql run` exit 0、文件 10000 字节。所以“必然结果”只剩前两条：`-1` 当退出码、失败不返回 `Result`；第 ③ 条曾经是“没有析构”的代价，而那个代价已经付掉了。

| 函数 | 签名 | 语义 |
| --- | --- | --- |
| `write_file` | `(String, String) -> Int` | 回写入字节数；失败 `-1` |
| `read_file` | `(String) -> (String, Int)` | 整个文件读进**本包分配**的 `String`，第二个是长度 |
| `open` | `(String, OpenMode) -> File` | 打开句柄；**打开失败不报错**，仍回一个 `File`，后续 `write` 回 `-1`（`q15-io-open` 实测） |
| `close_file` | `(File) -> Int` | `0`/`-1`；与 `File.close()`、以及 `File` 的析构走同一个私有 `release_record`（2026-12-02：不再是“同体都挂 `pub fn`”，而是同一个内部函数；`close_file` 保留为“要关闭状态”的显式入口） |
| `remove_file` / `rename_file` | `(String, ...) -> Int` | `0`/`-1` |
| `create_dir` / `remove_dir` | `(String) -> Int` | `create_dir` **不建中间目录** |
| `exists` | `(String) -> Bool` | 把**目录算存在** |
| `join_path` | `(String, String) -> String` | `/` 拼接，父串已尾随分隔符就不重复插 |
| `free_string` | `(String) -> Int` | 释放 `read_file`/`join_path`/`concat` 这类本包分配的 `String` |

**上表的订正（2026-12-01，按 HEAD `61fbcbf4` 快照逐条实测）**：旧表列了 `append_file`、`create_file`、`file_size`、`read_all` 四个函数——**它们在 HEAD 里一个都不存在**（`Select-String 'append_file|create_file|file_size|read_all'` 在 `stdlib/packages/io/src/lib.ql` 0 命中）；`read_file` 的签名也被写反了：它不是“读进调用方缓冲”的 `(String, *mut U8, Int) -> Int`，而是**返回新分配 `String` 的 `(String) -> (String, Int)`**（`io/src/lib.ql:266`，实测 `q16-io-readfile` exit 0；**2026-12-02 订正：行号随两个类型落地整体移动，`read_file` 今天是 `pub fn read_file`，旧引 `:266` 已失效**）。`read_all` 这个名字从来没有过。同理 `File.size()` 有、`file_size(path)` 没有——要区分文件与目录只能靠 `exists` + `open`/`read` 的返回值。

路径必须是 **NUL 结尾**的 C 串，而 `String` 的 ABI 不带终结符，所以每个入口先把路径 `malloc` 复制成 C 串、用完释放——这是这层唯一非「薄封装」的地方（`c_string` 是包内非导出 helper）。`read_file` 返回的 `String` 由本包分配，**必须**用 `free_string` 释放；对字面量调用 `free_string` 是调用方错误（字面量在只读数据段，不是堆块）——**且这个错误没有诊断**：实测 `free_string("abc")` 直接崩溃，exit **-1073740940**（`0xC0000374` 堆损坏，`target/api-audit/probe/q33-free-literal`）。

### 为什么这不是语言特性

三个包拿到的能力全部来自 `extern "c"` 加裸指针，**没有任何一条进了编译器**：没有新增语法，没有新增内建类型，没有改类型检查，也没有改 codegen。代价是要碰裸指针的地方都得进 `unsafe {}`（不是调用这些函数时进：`extern` 调用本身不要求 `unsafe`）——`ql check` 实测：`*p` 报 `dereferencing a raw pointer requires an `unsafe` block`，`p + 1` 报 `raw pointer arithmetic requires an `unsafe` block`。所以这层给的是**库能力**，不是**语言能力**：它没有给语言加析构函数、没有加所有权转移、没有加 prelude（`Result`/`Option` 仍要 `use`）——**注（2026-12-01，2026-12-02 订正）**：`impl Drop for X` 后来由编译器侧单独实现了（包内可用；跨包 glue 已于 2026-12-01 晚由 `60824e8c` 补上，见 [stdlib-api.md §2 规则 8](stdlib-api.md)），不是这三个包带来的，本节其余结论不受影响；**2026-12-02：`std.io` 已经用上它**（`File` 带 `impl Drop`，详见 [destructors.md 第十节](destructors.md)）；也没有让 `String` 变得可索引——`s[0]` 仍报 `indexing is not supported on type `String``、`s.len()` 仍报 `unknown member `len` on type `String``、`a + b` 仍报 `binary operator + expects numeric operands`，这三条 2026-12-01 复测仍成立，见 [当前支持基线](/roadmap/current-supported-surface)。

这层带来的新约束只有一条，但它会咬人：**导出名仍必须全库唯一**。十个包写作时合计 **159** 个 `pub fn`（152 自由 + 7 方法，订正：旧值为 155；**2026-12-02 实测 149 个 = 140 自由 + 9 方法**，`std.io` 现在是 12 自由 + 8 方法），实测有 5 组重名——`at`（`std.array` 对 `std.memory`）、`contains`/`index_of`/`is_empty`/`len`（`std.array` 对 `std.string`）。两个包同时在直接依赖图里、且这些同名函数真被调用到时，`ql run` 报：

```
error: `ql run` found conflicting direct dependency public function imports for `len`
note: first package: `std.array`
note: conflicting package: `std.string`
hint: keep direct dependency public function names unique until package-qualified dependency call lowering lands
```

`ql check` 不报，只有 `ql run`/`ql test` 报。**订正（2026-12-01）**：旧句“改名导入也不救——判重按**原始符号名**，与 `as` 后的别名无关”**是错的**。实测：两个包各用不同别名导入同名函数（`use std.array.len as array_len` + `use std.string.len as string_len`）**exit 5 通过**（`target/api-audit/probe/q25-name-collision`）；只有**裸名**导入才报上面这条（`q26-collide-bare`）。所以 `as` 能救调用点，救不了符号表。这与 §4 第 3 条、§6 第 5 条是同一件事，`std.string` 的 `order` 让位 `compare` 就是它的第一次实战。要真正解开，仍等 §6「需要补的语言能力」第 1 条（包限定调用在 codegen 落地）。

### 还在的东西

- 三个包的 `.qi` 已提交，`ql project emit-interface --check stdlib` 对十一个成员各回 `ok interface`。
- 本节所有行为由 `stdlib/packages/{string,memory,io}/tests/smoke.ql` 覆盖（**360 / 264 / 635** 行，订正：旧值为 352 / 249 / 332，按 HEAD 快照 `(Get-Content …).Count` 实测），`ql test stdlib` 全绿（HEAD 快照上 11 passed / 0 failed）。
- 下面这段在镜像这三包布局的草稿工程里 `ql check` 回 `ok:`、`ql run` 退出 **42**：

```ql
use std.io.free_string as free_string
use std.io.read_file as read_file
use std.io.write_file as write_file
use std.memory.alloc_bytes as alloc_bytes
use std.memory.release_bytes as release_bytes
use std.string.byte_at as byte_at
use std.string.len as len

fn main() -> Int {
    let text = "你好"
    if len(text) != 6 {
        return 1
    }
    let raw = alloc_bytes(8)
    let released = release_bytes(raw)
    let wrote = write_file("target/notes.txt", "abcd")
    let loaded = read_file("target/notes.txt")
    let (contents, length) = loaded
    let first = byte_at(contents, 0)
    let freed = free_string(contents)
    if released == 0 && wrote == 4 && length == 4 && first == 97 && freed == 0 {
        return 42
    }
    return 0
}
```

示例里 `你好` 的 `len(text)` 是 `6`，`write_file` 回 `4`、`read_file` 的第二项 `4`、首字节 `97`（`a`）——四个数都是实测值，不是估计。**注**：这段示例本身在 2026-12-01 没有重跑（它需要镜像三包布局的草稿工程，且 `ql run` 当时受工作树并发改动影响）；四个数值各自有独立探针支撑（`q16`/`q34`/`E23`），但**整段示例作为一份可执行文件**未重验。
