# 标准库设计

本文给 `stdlib/` 定一份最终形状：Go 标准库的「简洁」是怎么做到的，Qlang 现在偏离在哪，各个包应该导出什么，命名怎么定，怎么迁过去，以及哪些 Go 风格在今天的 Qlang 上做不到、缺哪种语言能力。前六节讲 Go 风格的五包（标量、数组、可选、结果、断言）；第 7 节讲后来落地的三个**不属 Go 形状**的包（`std.string` / `std.memory` / `std.io`）：它们是拿 C ABI 补语言缺口的库层实现，不是新的语言能力；第 8 节讲 2026-12-02 落地的两个控制台包（`std.out` / `std.input`）。**2026-12-02 实测**：`stdlib` 今天是 **12 个包**（上面十个 + `std.out` / `std.input`）+ 1 个示例，`ql test stdlib` 是 **13 passed / 0 failed**。（**2026-12-06 订正**：S4.0 后并 `std.sync` 是 **17 个包** + 1 个示例、**255 个 `pub fn`**，绿度 `ql test stdlib --link-input` 24 passed / 0 failed，见 §1 复测总表。）

判定基线：`ql 0.1.0`，`target/debug/ql.exe`。文中每个 `.ql` 示例都用 `ql check <file>` 实跑过，回 `ok` 才写进来。**订正（2026-12-02，实测于 2026-12-02）**：基线已移到 `F:\qlang\target\lead9\debug\ql.exe`（HEAD `4c350b21`）；§3 与 §7 末的示例按 `ql run` 重跑，退出码写在各自的实测注里，探针在 `target/docs-result/probes/`。初稿那句“示例跑在一个镜像了当时五包布局的草稿工作区里（包名 `core`/`array`/…）”描述的调用前缀 `core.abs` 今天编译不过——要写 `std.core.abs`；示例因此已改写为带 `std.` 前缀的消费包形式。前六节的示例跑在一个镜像了当时五包布局的草稿工作区里（包名 `core`/`array`/`option`/`result`/`test`，该草稿目录已不在仓库里）；第 7 节的示例跑在镜像 `std.string`/`std.memory`/`std.io` 三包布局的草稿工程里，判定版本、`sha256` 与测量时间写在该节开头。按本文落地后仓库里同样的调用前缀是 `std.core` 等。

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
| `div` | `(Int, Int) -> Option[Int]` | 商；除数为 0 时 `Option.None` | `quotient_or_zero_int`（已删） | 无（`Option` 已有；**2026-12-02 实测已落地**） |
| `rem` | `(Int, Int) -> Option[Int]` | 余；除数为 0 时 `Option.None` | `remainder_or_zero_int`（已删） | 无（同上） |
| `sum` | `[Int; N] -> Int` | 求和 | `sum_ints` | 无 |
| `product` | `[Int; N] -> Int` | 连乘 | `product_ints` | 无 |
| `average` | `[Int; N] -> Int` | 均值（`N == 0` 回 0） | `average_ints` | 无 |
| `min_of` | `[Int; N] -> Int` | 最小元素 | `min_ints` | 无 |
| `max_of` | `[Int; N] -> Int` | 最大元素 | `max_ints` | 无 |
| `median` | `[Int; N] -> Int` | 中位数（内部做原地交换，不跨包调 `array`） | `median_ints` | 无 |

删除 39 个：`*_bounds_*` 5 个、`lower_bound`/`upper_bound`/`range_span`/`abs_diff` 4 个、`is_*` 谓词 16 个、`in_*`/`is_outside_*` 6 个、`is_ascending/descending` 4 个、布尔 wrapper 9 个。`is_*` 全部可由调用方一行写出（`value % 2 == 0`、`value > 0`），布尔 wrapper 全部是运算符别名。

```ql
use std.core.abs as abs
use std.core.average as average
use std.core.clamp as clamp
use std.core.div as div
use std.core.median as median
use std.core.min_of as min_of
use std.option.Option as Option
use std.option.unwrap_or as unwrap_or

fn main() -> Int {
    let deviation = abs(0 - 12)
    let bounded = clamp(deviation, 0, 10)
    let coldest = min_of([4, 0 - 3, 9])
    let middle = median([7, 1, 3])
    let typical = average([2, 4, 6])
    let share_opt: Option[Int] = div(bounded, 4)
    let share: Int = unwrap_or(share_opt, 0 - 1)
    if share >= 0 {
        return share + coldest + middle + typical
    }
    return 0
}
```

**2026-12-02 实测**：这段作为消费包（`[dependencies]` 里写 `"std.core"` / `"std.option"` 的本地路径）`ql run` 退出 **6**（`2 + (0 - 3) + 3 + 4`，探针 `target/docs-result/probes/core`）。初稿的 `use core.abs as abs` 那种裸包名只在当年那份草稿工作区里成立，今天必须写包路径全名 `std.core.abs`。

**`div` 返回 `Option[Int]` 而不是 `(Int, Bool)`（2026-12-02 实测，已落地）**：除数为 0 时**商不存在**，`(Int, Bool)` 会把「没算过的 0」与「算失败的 0」压成同一个值。规则与逐包迁移表在 [标准库 API 规则](stdlib-api.md) 的§2 规则 5 与 §2.3。

> **订正（2026-12-02，实测于 2026-12-02）**：本节初稿写「`div` 用 `(Int, Bool)` 而不是 `Option[Int]`：解释器返回值是二元组」，2026-12-01 的订正写「`Option[Int]` 是目标形态，下方签名仍描述**今天**的实现」。**这两句今天都不是现状**：`stdlib/packages/core/src/lib.ql` 里是 `pub fn div(value: Int, divisor: Int) -> Option[Int]`、`rem(value: Int, divisor: Int) -> Option[Int]`，`(Int, Bool)` 与 `quotient_or_zero_int`/`remainder_or_zero_int` 一族已随 `4c350b21` 删除。下面的示例已按实测重写。

### `std.array`：17 → 12（另加 `Vec[T]` 的 10 个方法 —— 历史版本写作「13 个 `vec_*`」）

职责是「任意元素类型的切片结构操作」，与 `core` 的分界是：**结构归 `array`，算术归 `core`**。

| 函数 | 签名 | 作用 | 对应今天的函数 | 新能力 |
| --- | --- | --- | --- | --- |
| `len` | `[T; N] -> Int` | 长度 | `len_array` | 无 |
| `is_empty` | `[T; N] -> Bool` | 是否空 | 无 | 无 |
| `at` | `[T; N], Int -> Option[T]` | 越界安全索引 | ~~`at_array_or`~~（该名已删，今天就叫 `at`） | 无（**2026-12-02 实测已是这个形态**） |
| `first_or` | ~~`[T; N], T -> T`~~ | 首元素或回退值 | ~~`first_array`~~ | **未落地，且已于 2026-12-01 反向删除**：`first_or`/`last_or`/`vec_at_or` 三个 `_or` 形态随 `4c350b21` 之前的 `_or` 清理删掉（[`stdlib/README.md`](../../stdlib/README.md)「已删除的历史 API」），首/末元素写成 `unwrap_or(at(values, 0), d)` / `unwrap_or(at(values, len(values) - 1), d)` |
| `last_or` | ~~`[T; N], T -> T`~~ | 末元素或回退值 | ~~`last_array`~~ | 同上 |
| `contains` | `[T; N], T -> Bool` | 是否含该值 | `contains_array` | 无 |
| `index_of` | `[T; N], T -> Option[Int]` | 首次下标；没有则 `Option.None`（**2026-12-02 实测已落地**，不再是 `-1`） | 无 | 无 |
| `count` | `[T; N], T -> Int` | 出现次数 | `count_array` | 无 |
| `any` | `[T; N], (T) -> Bool -> Bool` | 任一满足 | `any_bool_array`（泛型化） | 无（函数类型可用） |
| `all` | `[T; N], (T) -> Bool -> Bool` | 全部满足 | `all_bool_array`（泛型化） | 无 |
| `reverse` | `[T; N] -> [T; N]` | 反转 | `reverse_array` | 无 |
| `sort` | `[T; N], (T, T) -> Bool -> [T; N]` | 按比较器排序 | 无（`median_ints` 里那份冒泡的内联版） | 无（函数类型可用） |

删除 12 个：`first_array`/`last_array`（当时计划并入 `first_or`/`last_or`；**2026-12-02 订正**：并入后那三个 `_or` 名字也在 2026-12-01 被删，等价物是 `unwrap_or(at(values, 0), d)`）、`count_mismatches_array`（`assert_eq` 的重复计数不该在库里）、`repeat_array`（`[value; N]` 是字面量语法）、`sum_int_array`/`product_int_array`/`average_int_array`/`max_int_array`/`min_int_array` 五个纯转发（数值归 `core`）、`all_bool_array`/`any_bool_array`/`none_bool_array`（布尔数组谓词，用 `any`/`all` 加一个 `(Bool) -> Bool` 即可）。`at` 由 `(values, index, fallback) -> T` 改为 `(values, index) -> Option[T]`：三参版本无法区分「值是 fallback」与「命中了等于 fallback 的值」。

```ql
use std.array.at as at
use std.array.contains as contains
use std.array.index_of as index_of
use std.array.is_empty as is_empty
use std.array.len as len
use std.array.reverse as reverse
use std.array.sort as sort
use std.option.Option as Option
use std.option.unwrap_or as unwrap_or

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
    let first = unwrap_or(at(flipped, 0), 0 - 3)
    let last = unwrap_or(at(flipped, len(flipped) - 1), 0 - 4)
    let where_two: Option[Int] = index_of(flipped, 2)
    let two_at = unwrap_or(where_two, 0 - 5)
    if is_empty(empty) {
        if contains(flipped, 2) {
            return first + last + middle + missing + empty_first + two_at
        }
    }
    return len(flipped) + two_at
}
```

**2026-12-02 实测**：`ql run` 退出 **4**（探针 `target/docs-result/probes/array`）。初稿那段里有两个今天不存在的东西：`first_or`/`last_or` 已随 2026-12-01 的 `_or` 清理删除（[`stdlib/README.md`](../../stdlib/README.md) 的「已删除的历史 API」），首/末元素现在写成 `unwrap_or(at(values, 0), d)` / `unwrap_or(at(values, len(values) - 1), d)`；`index_of` 已改为 `Option[Int]`，不能直接当 `Int` 参与 `+`。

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

初稿的 `unwrap` 与 `expect` 用「`extern "c" fn exit(code: Int)` + 自递归的 `halt` 助手」表达「必然不返回」。**订正（2026-12-02，实测于 2026-12-02）**：底类型 `Never` 已落地，今天 `stdlib/packages/option/src/lib.ql` 与 `result/src/lib.ql` 都写**非自递归**的版本，`exit` 声明成 `-> Never`：

```ql
extern "c" pub fn exit(code: Int) -> Never          // 只有 std.option 导出它

fn halt[T](code: Int, value: Option[T]) -> Never {
    exit(code);
}
```

（`std.result` 侧是 `fn halt[T, E](code: Int, value: Result[T, E]) -> Never`，`exit` 在那里是**私有** `extern`，理由见 [`stdlib/README.md`](../../stdlib/README.md)「`unwrap` / `expect`」段：两个直接依赖不能导出同名符号。）

`map`/`and_then` 的变换函数写成 `(T) -> T` 而不是 `(T) -> U`，代价是 `Option[Int] -> Option[String]` 这类映射只能由调用方自己写 `match`。**2026-12-02 复核**：跨包泛型桥今天的边界不是「调用点没标注就失败」，而是「每个类型参数都要能被推出来」——类型参数出现在**实参类型**里时从实参推，调用点不用标注（`target\docs-generic\probe\fin\f2`：`let mapped = opt_map(probe(1), bump)` 未标注，`ql run` exit 42）；类型参数**只在返回类型**里时（`vec_new` 的 `T`、`map_to` 的 `U`），调用点必须用标注把它钉住（同目录 `f3`：`let vector = vec_new(4)` exit 1，报「cannot synthesize direct dependency public function bridge for generic function」并点名 `vec_new`；`f4`：`let vector: Vec[Int] = vec_new(4)` exit 42）。所以要不要把 `map` 放宽成 `(T) -> U` 不是「桥做不做得到」：`(T) -> U` 的实现在标注的调用点已经能桥（`probe\depmap` 的 `pub fn map_to[T, U](value: Option[T], transform: (T) -> U) -> Option[U]`；`f6`：`let mapped: Option[String] = map_to(make(1), to_text)` exit 42；`f10`：把 `(Int) -> String` 先绑成带标注的 `let` 再传，exit 42），代价是**每个**调用点都得标注（`f5` 同源码不标注 exit 1）。`(T) -> T` 是把这个标注负担推给库，换调用点清爽。

```ql
use std.option.Option as Option
use std.option.and_then as and_then
use std.option.filter as filter
use std.option.map as map
use std.option.unwrap_or as unwrap_or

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

**2026-12-02 实测**：`ql run` 退出 **28**（`7 + 14 + 7 + 0`，探针 `target/docs-result/probes/option`）；`map`/`filter`/`and_then` 仍是**自由函数**（`std.option.map` 等），`Option` 上的方法形态**没有**落地。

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

`map`/`and_then` 加 `_ok` 后缀、错误类型钉在 `Int`，是被两条运行时限制逼出来的（§6）：跨包同名导出冲突禁止 `option.map` 与 `result.map` 并存于同一依赖图（**2026-12-02 复核**：这条今天仍由 `ql run` 的 `found conflicting direct dependency public function imports` 守着；今天**真正**的重名只剩一组 `write`，见 §7），泛型桥接又只接受「实参推得出、或调用点标注了」的类型参数——`map` 的 `(T) -> T` 让 `T` 从实参就定了，调用点因此不用标注（2026-12-02 实测 `target\docs-generic\probe\fin\f2` exit 42）。`_ok` 后缀在这里不是类型后缀，而是「成功侧」的方向标记，和 `map_err` 成对。

```ql
use option.Option as Option
use std.result.Result as Result
use std.result.and_then_ok as and_then_ok
use std.result.is_ok as is_ok
use std.result.map_err as map_err
use std.result.map_ok as map_ok
use std.result.unwrap_ok_or as unwrap_ok_or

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

**2026-12-02 实测**：`ql run` 退出 **4**（`unwrap_ok_or(relabelled, 0)` 是 4 —— `map_err(halve(7), relabel)` 把 `Err(13)` 改成 `Err(14)`，再被 `unwrap_ok_or` 换成 fallback 4，探针 `target/docs-result/probes/result`）；`is_ok`/`map_ok`/`map_err`/`and_then_ok`/`unwrap_ok_or` 仍是自由函数。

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
use std.array.len as len
use std.option.Option as Option
use std.result.Result as Result
use std.test.assert_eq as assert_eq
use std.test.assert_err as assert_err
use std.test.assert_none as assert_none
use std.test.assert_some as assert_some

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

**2026-12-02 实测**：`ql run` 退出 **0**（六个断言全通过，探针 `target/docs-result/probes/test`）。

`assert_eq` 对数组和枚举**目前只在 `ql check` 阶段通过，`ql build` 会拒绝**（§6），所以断言数组相等要用 `assert_eq(array.len(a), array.len(b))` 加逐元素断言，直到结构相等性落地。

### 汇总

| 包 | 原 | 现 | 净变化 |
| --- | --- | --- | --- |
| `std.core` | 55 | 16 | -39 |
| `std.array` | 17 | 12（+`Vec[T]` 的 10 个方法） | -5 |
| `std.option` | 6 | 10 | +4 |
| `std.result` | 10 | 12 | +2 |
| `std.test` | 83 | 6 | -77 |
| 合计 | 171 | 69 | **-102** |

`std.array` 的 `Vec[T]` 是在本文成稿后新增的堆容器层，不在 §3 表内；**2026-12-05 方法化**：那 11 个 `vec_*` 自由函数已删，表面改成 `impl[T] Vec[T]` 的 10 个方法（`new`、`&self` 的 `len`/`capacity`/`is_empty`/`get`、`var self` 的 `set`/`push`/`pop`/`clear`、`move self` 的 `free`），只剩 `vec_alloc` / `vec_release` 两个非泛型分配器入口。上表「现」列计入它们后 `std.array` 实际是 22 个 `pub fn`（10 个定长 helper + 10 个方法 + 2 个分配器入口，实测于 2026-12-05），五包合计 66。迁移完成后的实测（2026-11-30）：`ql test stdlib` 6 passed / 0 failed、`ql project emit-interface --check stdlib` 6 个 `ok interface`。**这两个数已被包数扩张取代，订正（2026-12-01）**：HEAD `61fbcbf4` 上 `ql test stdlib` 是 **11 passed / 0 failed**、`ql project emit-interface --check stdlib` 是 **11 个 `ok interface`**（`target/api-audit/report.md` 的基线实测）。**再订正（2026-12-02，实测于 2026-12-02，HEAD `4c350b21`）**：`stdlib` 已是 **12 个包**（多了 `std.out` / `std.input`），`ql test stdlib` 是 **13 passed / 0 failed**、`ql project emit-interface --check stdlib` 是 **13 个 `ok interface`**、`ql check --sync-interfaces stdlib` 是 **14 行 `ok:`**（12 个包的 `src/lib.ql` + starter 的 `lib.ql` 与 `main.ql`）。上表的 171 → 69 是五包时代的账，不能与今天全库的 169 个 `pub fn`（122 自由 + 47 方法，实测于 2026-12-05）直接相加。**另注**：同一份文档 §7 原写 `6 passed / 6 ok interface`，与它自己的 `:443` 的 11 个 `ok interface` 互相矛盾；11 是当时的正确值。**再订正（2026-12-03 实测，HEAD `e7e2da64`）**：今天 `ql test stdlib` **13 passed / 0 failed**、`ql project emit-interface --check stdlib` **13 个 `ok interface`**、十二包合计 **176 = 138 个自由函数 + 38 个类型上的方法**（2026-12-04 复测）。**再订正（2026-12-05 实测）**：`std.array` 的 `Vec[T]` 方法化之后全库是 **169 = 122 个自由函数 + 47 个类型上的方法**（`std.array` 的自由函数 21→12、方法 0→10；`std.out` 同日在 `6011cd24` 少了 5 个 `pub fn`）。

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

- `ql test stdlib` 必须是 `6 passed; 0 failed`（**这是五包时代（2026-11-30）的验收值。2026-12-01 是 11 passed / 0 failed，2026-12-02 实测已是 13 passed / 0 failed**——多了 `std.out` / `std.input` 两个包的冒烟测试，见 §3 末的订正与 §7；`stdlib/README.md` 当时写的 5/1 也已过期）。**2026-12-06 订正：17 包 + starter 共 24 个用例，`ql test stdlib --link-input <libql_runtime.a>` 是 24 passed / 0 failed；纯 `ql test stdlib` 是 20 passed / 4 failed（`std.chan`/`std.atomic`/`std.thread`/`std.sync` 需 runtime 链接）。**
- `ql project emit-interface --check stdlib` 必须 6 个 `ok interface`（`std.core`/`std.option`/`std.result`/`std.array`/`std.test`/`stdlib.starter`）——**同上，五包时代的验收值；HEAD `61fbcbf4` 是 11 个包、11 个 `ok interface`，2026-12-02 实测（`4c350b21`）是 12 个包、13 个 `ok interface`**。**2026-12-06 订正：17 个包、18 个 `ok interface`。**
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

**3. 数组与枚举的 `==` —— 2026-12-04 起已可用（本条的当年形态如下）。** 今天 `==` / `!=` 按结构比较：struct 逐声明字段、数组与元组逐元素、enum 先比 tag 再比载荷、`String` 字段按内容（`memcmp`）、裸指针字段按地址；`ql check` 与 `ql build` 共用同一个判据 `structurally_comparable`（`crates/ql-typeck/src/types.rs`），所以不再有「check 通过、build 拒绝」的分裂。不能比较的类型（`Char`、`Bytes`、`Void`、`Never`、函数值、`TaskHandle`）在**类型检查阶段**就报 `equality operator `==` expects structurally comparable operands`。回归：`tests/codegen/pass/aggregate_equality.ll`、`ramdon_tests/executable_examples/96_sync_aggregate_equality.ql`（退出码 42）。`std.test` 的 `assert_eq` / `assert_ne` 因此对数组与 enum 也**真比较**（`stdlib/packages/test/tests/smoke.ql` 已把逐元素断言改成整数组比较）。

当年的形态：`fn same[T](l: T, r: T) -> Bool { return l == r }` 配 `same([1, 2], [1, 2])`：`ql check` 回 `ok`，`ql build` 报：

```
error: LLVM IR backend foundation only supports integer, float, bool, or string equality comparisons
```

这条曾经决定了 `std.test` 不能只留 6 个 `assert_eq[T]` 就宣称「断言通用」：它对数组/枚举是**假通过**。

**4. 模块限定调用（`core.max_int(...)`）——2026-12-02 复核后已可用，2026-12-05 复核后边界更清楚。** 今天的规则是：`use std.core` 之后写 `core.max(...)` 可用；`use std.array as array` 之后 `array.len(values)` 可用；`use <dep> as <alias>` 之后 `<alias>.max(...)` 也可用；两个直接依赖导出同名 `pub fn` 时，各起别名后 `alpha.twice(10)` / `beta.twice(10)` 同时可用。**仍然不行的两种写法**：不起别名写全 `std.core.max(...)`（已 `use std.array` 再写 `std.array.len(values)` 也一样）仍报 `cannot lower unresolved names`；**单文件模式**（不经过包/工作区）里 `use std.array as array` + `array.len(values)` 报 ``imported value lowering yet: `std.array` has no declaration in this module``。当年的形态：`ql check` 回 `ok`，`ql run` 报：

```
error: LLVM IR backend foundation cannot lower unresolved names
```

所以调用方必须 `use core.max_int as max_int` 平铺导入，而平铺导入正是第 5 条冲突的来源。Go 的 `strings.TrimSpace` 风格依赖**包限定调用的 lowering**；缺了它，「一物一名」只能靠全库唯一来保障，`option.map` 与 `result.map` 就不能同名。**纠正（2026-12-05 实测）**：这款 lowering 在项目模式里已经有了（本节开头两种写法），所以第 5 条的「全库唯一」现在只剩**扁平同名导入**这一个形态；限定调用不需要唯一名字。

**5. 跨包的公开函数名必须全图唯一。** `option` 与 `result` 都导出 `unwrap_or` 时，两个包作为同一程序的直接依赖，`ql run` 报：

```
error: ql run found conflicting direct dependency public function imports for `unwrap_or`
note: conflicting package: `result`
hint: rename one import (`use dep.describe as other_name`) so each package gets its own local name, or call through a module alias (`use dep as name`)
```

诊断自己写出了出路：**在包限定调用落地前，导出名必须全库唯一**。这是本设计里 `map_ok`/`and_then_ok`/`unwrap_ok_or`/`unwrap_ok`/`expect_ok` 这套 `_ok` 后缀的直接原因 —— 它们是让位给工具链，不是设计偏好。这也是推荐方案 B 而不是 C 的原因之一。**纠正（2026-12-05 实测）**：包限定调用已经在项目模式落地（第 4 条），所以这条规则收窄为「**扁平**同名导入仍冲突」；诊断文案本身也已换成 `rename one import (…), or call through a module alias (…)`，两条出路写在同一行里。`_ok` 后缀是历史账，不是今天的硬约束。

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

## 7. 已落地的 C-ABI 层：`std.string` / `std.memory` / `std.io` / `std.fs` / `std.time` / `std.mmio`

前六节讲的是五个 Go 风格包（标量、数组、可选、结果、断言）的形状。本节的这几个包不是同类东西：它们的职责是**通过 C ABI 拿到语言本身还没有的能力**——堆、被释放的字节、文件、volatile 设备寄存器。它们全部用 Qlang 写成，只靠 `extern "c"` 声明与裸指针，**没有改编译器一行**；`std.mmio`（S5.3a）同样只是 6 条声明 + 薄转发，取地址仍要 `unsafe`，ABI v1.5 的 `qlrt_mmio_*` 由 `ql-runtime` 提供。

判定：`ql 0.1.0`，`target/debug/ql.exe`，HEAD `61fbcbf4`，测量时间 2026-12-01。**再测（2026-12-02，实测于 2026-12-02，HEAD `4c350b21`，`F:\qlang\target\lead9\debug\ql.exe`）**：本节的行数、`pub fn` 数与 `std.io` 的失败形态都已按今天重测，逐处写在下面的订正里。**订正记录**：本节初稿写“HEAD `de441c76`、sha256 `936F2232…F317`”——HEAD 已前进到 `61fbcbf4`，那个 sha256 属于当时那个 `ql.exe`，今天不可复算（同一 commit 也可能因构建环境不同而不同），所以已删；本节下面的行数/函数数按 `target/api-audit/stdlib-head/`（`git archive HEAD stdlib` 的快照）重测，命令见下表后的订正段。

**2026-12-07 复测总表（当前面；本节下面的逐节表格与“订正”段是历史层，冲突时以本表为准）**：`ql 0.1.0`，二进制是 `92321abd` + task-217 工作树在 `D:\qlang-cargo\fmtstd` 上的构建产物；`stdlib/qlang.toml` 是 **21 个包 + `stdlib/examples/starter`**（`std.task`、S4.0 的 `std.chan` / `std.atomic` / `std.thread` 与 `std.sync` 于 2026-12-06 计入，此前记 12 包；`std.fs` / `std.time` 于 2026-12-07 计入，此前记 17 包；S5.3a 的 `std.mmio` 于 2026-12-07 计入，此前记 19 包；`std.env` 于 2026-12-07 计入，此前记 20 包）。**std-fmt 再复测（2026-12-07，task-217）**：下表已全量重测；增量是 `std.strconv` 的 `format_u64` / `format_u64_radix`（+2 自由函数、+35 行）与 `std.string` 的 `pad_left` / `pad_right`（+2 方法、+52 行），上一版 315 = 185 + 130 是同日早先快照。**末次复测（2026-12-07，HEAD `f54e4edf`）**：本表按只读 git 重测（物理行含空行；`pub fn` = 自由函数与 `impl` 方法），绿度取自 `target/tester/B7_08_check_dot_f54e4edf.log` 的 `ql test stdlib` 与 `emit-interface` 实跑。

| 包 | `src/lib.ql` | `pub fn` | `tests/smoke.ql` |
| --- | --- | --- | --- |
| `std.array` | 355 | 22 = 12 自由 + 10 `Vec` 方法 | 289 |
| `std.atomic` | 294 | 39 = 17 自由 + 22 方法 | 56 |
| `std.chan` | 157 | 18 = 9 自由 + 9 方法 | 82 |
| `std.core` | 154 | 16（0 方法） | 78 |
| `std.env` | 351 | 6 = 4 自由 + 2 方法 | 267 |
| `std.fs` | 736 | 18 = 17 自由 + 1 方法 | 401 |
| `std.hashmap` | 1849 | 42 = 18 自由 + 24 方法 | 693 |
| `std.in` | 359 | 4（0 方法） | 109 |
| `std.io` | 1172 | 31 = 15 自由 + 16 方法 | 965 |
| `std.memory` | 363 | 19（0 方法） | 412 |
| `std.mmio` | 58 | 6（0 方法） | 44 |
| `std.option` | 83 | 10（0 方法） | 156 |
| `std.out` | 764 | 24 = 14 自由 + 10 `Line` 方法 | 179 |
| `std.result` | 103 | 12（0 方法） | 130 |
| `std.strconv` | 306 | 11 = 10 自由 + 1 方法 | 272 |
| `std.string` | 1349 | 60 = 10 自由 + 50 方法 | 542 |
| `std.sync` | 389 | 19 = 0 自由 + 19 方法 | 147 |
| `std.task` | 59 | 5（0 方法） | 0 |
| `std.test` | 53 | 6（0 方法） | 59 |
| `std.thread` | 30 | 2（0 方法） | 39 |
| `std.time` | 83 | 3（0 方法） | 84 |
| **合计（21 包）** | **9067** | **373 = 209 自由 + 164 方法** | **5004 行 / 20 个 smoke 文件**（`std.task` 无 smoke；`ql test stdlib` 共 30 passed，含 starter 的 1 个用例） |

方法数里有 5 个是错误契约改动（`IoError.code` / `ParseError.code` / `MapError.code` / `CapacityError.code` 于 2026-12-06，`FsError.code` 于 2026-12-07，见 [stdlib-error-contract.md](stdlib-error-contract.md)），所以旧账 173 = 126 + 47 在加码前成立、13 包加码后是 177；S4.0 三包与方法化后 16 包合计 **236 = 154 自由 + 82 方法**；2026-12-02 的 178 = 140 + 38 与 2026-12-04 的 179 = 139 + 40 是更早快照上的测法，逐包相加今天无法复算，只作历史。

绿度（同一次构建，2026-12-07 末次复测）：`ql test stdlib` **30 passed / 0 failed**（纯 `ql test stdlib`，链接阶段自动补运行时静态库）；`ql project emit-interface --check stdlib` **22 个 `ok interface`**；`ql check --sync-interfaces stdlib` **23 行 `ok:`**（21 个包 + starter 的 `lib.ql` 与 `main.ql`）、0 error；`ql check stdlib` 退出 0；版本控制里的 `.qi` 共 **22 个**（21 包 + `stdlib.starter`）。测量命令：`(Get-Content <pkg>\src\lib.ql).Count`、`(Select-String -Path <pkg>\src\lib.ql -Pattern '^pub fn ').Count`、`(Select-String -Path <pkg>\src\lib.ql -Pattern '^    pub fn ').Count`、`(Get-Content <pkg>\tests\smoke.ql).Count`。

> 2026-12-06 已并入 `std.sync`（见上表 16 包）；2026-12-07 追加 `std.fs` / `std.time`（见上表 19 包）与 `std.env`（现 21 包）；`docs/roadmap/current-supported-surface.md` 与 `stdlib/README.md` 已同步。

| 包 | `src/lib.ql` | `pub fn` | `extern "c"` 声明 | `tests/smoke.ql` |
| --- | --- | --- | --- | --- |
| `std.string`（2026-12-02 实测） | **739** 行 | **1 自由函数 + 18 个 `extend String` 方法 = 19** | 2（`malloc`、`memcpy`） | **381** 行 |
| `std.memory`（2026-12-02 实测） | **219** 行 | **20**（0 个方法） | 7（`malloc`、`calloc`、`realloc`、`free`、`memset`、`memcpy`、`memmove`） | **324** 行 |
| `std.io`（2026-12-02 实测） | **741** 行 | **12 自由函数 + 8 个方法 = 20** | **14**（`_wfopen`、`fwrite`、`fread`、`fclose`、`_fseeki64`、`_ftelli64`、`_wremove`、`_wrename`、`_wmkdir`、`_wrmdir`、`_waccess`、`MultiByteToWideChar`、`malloc`、`free`） | **823** 行 |

**这一行表的订正（2026-12-02，按 HEAD `4c350b21` 重测；括号里是 2026-12-01 的旧值）**：`std.string` 623→**739** 行（`pub fn` 22 自由 → **1 自由 + 18 个 `extend String` 方法**，因为字符串动作已方法化，只剩 `join` 还是自由函数，`stdlib/packages/string/src/lib.ql:416`）、冒烟 360→**381**；`std.memory` 288→**219** 行（29→**20** 个 `pub fn`，`zero_bytes`/`copy_bytes`/`move_bytes`/`at`/`get`/`set`/`fill`/`swap`/`realloc_typed` 已删）、冒烟 264→**324**；`std.io` 635→**741** 行（11 自由 + 6 方法 → **12 自由 + 8 方法**：`close_handle`/`close_file` 与 `File.close`/`File.view` 是新增的那几个；`FileHandle` 6 个方法与 `File` 2 个方法）、冒烟 635→**823**。**再订正（2026-12-05 实测，HEAD `3691928e` 之后）**：`std.io` 现在是 **11 自由 + 6 方法 = 17 个 `pub fn`**——`FileHandle`、`File.view`、`close_handle` 已随 `&self` 落地删除（`FileHandle` 那 6 个方法就是 `File` 自己今天的 6 个方法，接收者从 `self` 换成了 `&self`），所以上面 12+8=20 那一格是 2026-12-02 的历史值。**这一行表的订正（2026-12-01，按当时 HEAD 快照逐条实测）**：旧值 `std.string` 565 行 / smoke 352 行、`std.memory` 236/249、`std.io` 478 行 / 13 个 `pub fn` / 13 个 extern / smoke 332 行**全部对不上 HEAD**。实测命令：`(Get-Content <pkg>\src\lib.ql).Count`、`(Select-String -Path <pkg>\src\lib.ql -Pattern '^pub fn ').Count`、`(Select-String -Path <pkg>\src\lib.ql -Pattern '^\s+fn [a-z_0-9]+\(').Count`、`(Get-Content <pkg>\tests\smoke.ql).Count`。`std.io` 的 13→11 与“6 个方法”是两件事：函数数变了（`append_file`/`create_file`/`file_size`/`read_all` 这一代已不在，见下 §`std.io` 节），而且面已按 [stdlib-api.md §3.1](stdlib-api.md) 迁到 `File` 方法。

规模命令：`(Get-Content stdlib/packages/<pkg>/src/lib.ql).Count`、`(Select-String -Path ... -Pattern '^pub fn ').Count`、`(Select-String -Path ... -Pattern '^\s{4}fn [a-z_0-9]+\(').Count`。HEAD 快照现况（`stdlib/qlang.toml` 十个 std 包加 `examples/starter`）：`ql test stdlib` **11 passed / 0 failed**、`ql project emit-interface --check stdlib` **11 个 `ok interface`**、`ql check stdlib` 退出 0；十包合计 **159** 个 `pub fn`（**152 个自由函数 + 7 个类型上的方法**，`^pub fn ` 与 `^    pub fn ` 分别计数相加）。**再测（2026-12-02，实测于 2026-12-02，`stdlib/qlang.toml` 是 12 个 std 包加 `examples/starter`）**：`ql test stdlib` **13 passed / 0 failed**、`ql project emit-interface --check stdlib` **13 个 `ok interface`**、`ql check --sync-interfaces stdlib` 是 **14 行 `ok:`**、`ql check stdlib` 退出 0；**全库 178 个 `pub fn` = 140 个自由函数 + 38 个类型上的方法**（**2026-12-04 复测是 179 = 139 + 40**）。**旧值 155 无法从表里复算**：逐包自由函数相加是 152，155 与 13 是同一处旧口径的残留。**订正（2026-12-01）**：这些绿度是在 HEAD 快照（`target/api-audit/stdlib-head/`）上测的；当时工作树另有会话在改 `stdlib/packages/io`，工作树上 `ql test stdlib` 为 exit 1（`io/src/lib.ql:784:12: the destructor drop cannot be called; it runs automatically when the value leaves scope`），与本节的数字无关。（2026-12-06 订正：规模与绿度以本节开头的「2026-12-06 复测总表」为准——17 包、`lib.ql` 合计 5359 行、255 = 154 自由 + 101 方法、`ql test stdlib --link-input` 24 passed、`emit-interface --check` 18 个 `ok interface`、`check --sync-interfaces` 19 行 `ok:`；**2026-12-07 再订正**：追加 `std.fs` / `std.time` 后 19 包、`lib.ql` 合计 5819 行、271 = 169 自由 + 102 方法、`ql test stdlib` 26 passed、`emit-interface --check` 20 个 `ok interface`、`check --sync-interfaces` 21 行 `ok:`、`.qi` 20 个；**S5.3a 再订正**：加 `std.mmio` 后 20 包（当时记 5850 行为旧口径）；**strutil 再订正（2026-12-07）**：`std.string` 加词法面 +16 后合计 **6936** 行、**331 = 193 自由 + 138 方法**、`ql test stdlib` 29 passed、`emit-interface --check` 21 个 `ok interface`、`check --sync-interfaces` 22 行 `ok:`、`.qi` 21 个；**末次再订正（2026-12-07，当前面）**：计入 `std.env` 后 21 包、`lib.ql` 合计 **9067** 行、**373 = 209 自由 + 164 方法**、`ql test stdlib` 30 passed、`emit-interface --check` 22 个 `ok interface`、`check --sync-interfaces` 23 行 `ok:`、`.qi` 22 个；本段及以下的 159 / 178 / 179 与 11 / 13 / 24 / 26 / 29 passed 都是更早快照的历史值。）

### `std.string`：按字节，不按字符

> 字符串的三种形态（今天的可复制 `String`、P1 的 `StringView`、P2 的拥有型 `String`）与释放闸门的边界见 [String 所有权计划](../plans/2026-12-05-string-ownership-plan.md)。今天仍是可复制 + 手动 `free_string` 的过渡形态；`StringView` 已落地：`String.view()` 给出零拷贝只读视图，视图**生命周期跟随源块、API 不负责释放**（源块仍由调用方 `free_string` 归还）；2026-12-07 strutil 词法面（`find` / `find_from` / `rfind` / `index_of_byte` / `slice` / `trim*`）的自由函数与 `StringView` 方法都建在它上面。

`String` 的 ABI 是 `{ ptr, i64 }`（字节指针 + 字节长度，见 [当前支持基线](/roadmap/current-supported-surface) 的「`String` 是只读视图」条）。`std.string` 不下探 UTF-8：**所有下标与长度都是字节**。实测（下面 `.ql` 与本节末示例同法构建，程序退出码 42）：

| 调用 | 结果 | 说明 |
| --- | --- | --- |
| `len("abc")` | `3` | ASCII 上字节数等于字符数 |
| `len("你好")` | `6` | 两个三字节码位，**不是** `2` |
| `byte_at("你好", 0)` | `228` | `U+4F60` 的 UTF-8 首字节 `0xE4` |
| `byte_at("abc", 3)` | `Option.None` | 越界。**2026-12-02 实测**：`byte_at` 今天是 `extend String` 的方法、返回 `Option[Int]`（`stdlib/packages/string/src/lib.ql`），不是 `-1` 哨兵 |
| `slice("你好", 0, 1)` | 长度 `1` | **切断了 UTF-8 序列**，`slice` 不报错也不回退 |
| `index_of("你好", "好")` | `Option.Some(3)` | 返回值是**字节**偏移；**2026-12-02 实测**外层的 `Some` 已随 `Option` 落地 |
| `index_of("abc", "")` | `Option.Some(0)` | 空针从 0 处匹配 |
| `last_index_of("abc", "")` | `Option.Some(3)` | 空针的最后一处在末尾，与 `index_of` 的 0 对称 |
| `slice("abc", 1, 99)` | 长度 `2` | 两端夹到范围内 |
| `slice("abc", 2, 1)` | 长度 `0` | 反向区间给空串 |

**这一栏的旧值（`len`/`byte_at`/`slice`/`index_of`/`last_index_of` 这些自由函数加 `-1`/裸 `Int`）在 2026-12-02 已不成立**：它们全是 `extend String` 上的方法，且三个可失败的下标族返回 `Option[Int]`；表里的数值仍是实测值，只是外面多了一层 `Option`。三路比较叫 **`order`，不叫 `compare`**：`std.core` 已经有 `compare(Int, Int)`，而跨包直接依赖的公开函数导入是**按原始符号名**判重的（`crates/ql-cli/src/dependency_bridge_public_function_errors.rs:34-43` 的 `DependencyConflict` 分支），两个包同时进依赖图就在 `ql run` 阶段报错。`order` 是字典序折成 `-1`/`0`/`1`，调用方只该依赖符号。**订正（2026-12-01）**：这段说“判重按原始符号名、`use … as` 不救”**只对类型成立，对函数不成立**——两个包各用不同别名导入同名函数（`use std.array.len as array_len` + `use std.string.len as string_len`）实测 **exit 5 通过**（`target/api-audit/probe/q25-name-collision`）；裸名导入才报 `found conflicting direct dependency public function imports for `len``（`q26-collide-bare`）。

分配：`concat`/`slice`/`repeat`/`trim`/`to_upper`/`to_lower`/`replace`/`split_into`（以上是 `extend String` 的方法）与自由函数 `join[N](values: [String; N], separator: String) -> String`（**2026-12-04 起是泛型数组形态**，此前是 `values: *const String, count: Int` 的指针加计数形态）的每个结果都是**新分配的一块 `malloc` 内存**，由调用方拥有。**订正（2026-12-02，实测于 2026-12-02）**：旧句列的 `join_tail`/`join_two` **在 HEAD 不存在**（`Select-String 'join_tail|join_two'` 在 `stdlib/packages/*/src/lib.ql` 0 命中），`join` 是 `*const String` + 计数 + 分隔符的**具体函数**（`string/src/lib.ql:416`），不是泛型函数。**订正（2026-12-01）**：旧句“语言没有析构函数”**已过时**——`impl Drop for X` 在包内已实现并真跑（`target/api-audit/c01-drop-runs` exit 7、`c06-drop-insidelib` exit 9），跨包 Drop glue 已于 2026-12-01 晚由 `60824e8c` 落地（`target/drop-crosspkg/probe/verify` 实测；`std.io` 的 `File` 在 2026-12-02 已用它，见 [destructors.md 第十节](destructors.md)）。但这条对本节**结论没变**：`String` 是唯一的析构豁免（`docs/design/destructors.md` 第七节：`String` 今天保持可复制、由调用方 `free_string` 释放，这是**过渡形态**——P2 目标见 [String 所有权计划](../plans/2026-12-05-string-ownership-plan.md)），所以**这一层返回的 `String` 仍不会被自动释放**，也没有把外来块的所有权转出去的形式，**库不释放、也不能释放**——`std.memory` 的 `release_bytes` 或 `std.io` 的 `free_string` 仍是调用方的责任。

**2026-12-04 实测，`std.string` 的公开面新增三个 `String` 原语**（`stdlib/packages/string/src/lib.ql`，签名文本取自 `ql project emit-interface stdlib` 生成的 `stdlib/packages/string/std.string.qi`）：`extend String` 上的 `pub fn cell(&self) -> *const U8`（`{ ptr, i64 }` 的数据指针那一半；2026-12-05 起是 `&self`，此前按值收一份 `String`）与 `pub fn set_byte(var self, index: Int, byte: Int) -> Bool`（原地写一个字节，越界返回 `false`），以及包级自由函数 `pub fn adopt(block: *mut U8, bytes: Int) -> String`（把已分配的一块内存认领成一个 `String`）。`set_byte` 是 `extend` 方法、`adopt` 是自由函数，理由是实测的：**没有接收者的 `extend` 成员拿不到跨包桥接声明**（`LLVM IR backend foundation does not support imported value lowering yet: ... has no declaration in this module`），所以 `adopt` 只能以自由函数发布；`cell`/`set_byte` 有接收者，是方法。`std.io` 的私有 `text_base` 已删并由 `.cell()` 取代。
**2026-12-06 实测，`std.string` 新增只读视图 `StringView`**（`stdlib/packages/string/src/lib.ql`，签名取自重新生成的 `stdlib/packages/string/std.string.qi`）：`pub struct StringView { cell: *const U8, length: Int }` 是 `String` 的只读借影——`*const U8` 指针加字节长度，**零拷贝、不拥有内存、不改变 `free` 语义**。它自己只有只读方法：`len` / `is_empty` / `pointer` / `byte_at(Int) -> Option[Int]` / `order(StringView) -> Int` / `starts_with` / `ends_with` / `index_of` / `last_index_of` / `contains` / `split_count(StringView) -> Int`，以及唯一会分配的 `copy(&self) -> String`。取视图入口是 `extend String` 上的 `pub fn view(&self) -> StringView`；接受视图参数的只读查询以 `*_view` 后缀并列在 `String` 上（`starts_with_view` / `ends_with_view` / `index_of_view` / `last_index_of_view` / `contains_view` / `order_view`），原有的按值 `String` 方法**一个都没有改签名**——这条是硬约束：静默把按值 `String` 参数（[String 所有权计划](../plans/2026-12-05-string-ownership-plan.md) §3.3 在 `a7c96d7c` 上复测为 254 个）换成视图会打断所有现有调用点与 `free_string` 的所有权链。切到视图的是实现层：`byte_at_index` / `order_text` / `starts_with_text` / `ends_with_text` / `index_of_text` / `contains_text` / `matches_at` / `last_index_of_text` / `count_matches` / `split_count_text` 全部改成对视图的一行转发，公开面因此零语义变化。

所有权规则（owned 与 view 的分工，与 [ownership.md §六](ownership.md) 规则 3 同口径）：`String` 是堆块的所有者（可复制、无 `Drop`、用 `free_string` 手动结束，见 [destructors.md 第七节](destructors.md)）；`StringView` 只是读取窗口，既不能释放、也不能离开被借的 `String` 还活着。**跨包实测**（`crates/ql-cli/tests/project_run_string_view.rs`，真实 `stdlib/packages/string`，5 passed）：`view.pointer() == text.cell()` 证明同一块字节；`"你好".view().len() == 6` 证明长度是字节；`copy()` 内容相等但指针不同；写穿原 `String` 后视图看到新字节。

| 场景 | 用 | 所有权 |
| --- | --- | --- |
| 只需要读、不想复制 | `String.view()` 或 `StringView` 参数 | 调用方保留 `String`，视图不接管释放 |
| 已看到视图、需要长期保存 | `StringView.copy()` | 返回新的 `String`，调用方成为所有者 |
| 要写出/替换/释放 | `String` 本身 | 按原 `free_string` 规则，视图入口拿不到 |

**限制（如实记录，不是待办）**：语言没有隐式转换，`String` 与字面量都不会自动变成 `StringView`（把字面量传给视图参数报 `call argument has type mismatch: expected `StringView`, found `String``），要显式写 `"literal".view()`；反方向视图也进不了释放入口（`free_string(text.view())` 报 `expected `String`, found `StringView``）。这两条正是所有权边界的作用：`free` 的 P0 fail-closed 守卫（[ownership.md §六](ownership.md) 规则 3、`crates/ql-cli/tests/project_run_free_ownership.rs`）不需要为视图加例外。

### `std.memory`：分配原语

四个 `*_bytes`（`alloc_bytes`/`alloc_zeroed_bytes`/`realloc_bytes`/`release_bytes`）是非泛型薄封装，状态一律用 `Int` 返回（`0` 成功），不是 `Bool` 也不是 `Option`。**2026-12-07 复测**：`std.memory` 今天 19 个 `pub fn`、0 个方法（`stdlib/packages/memory/src/lib.ql` 336 行）：`alloc_bytes`/`alloc_zeroed_bytes`/`realloc_bytes`/`release_bytes`、`alloc`/`alloc_zeroed`/`release`/`read`/`write`、`box_new`/`box_get`/`box_set`/`box_take`/`box_take_default`/`box_free`/`box_release`、`block_new`/`block_address`/`block_size`/`block_is_empty`/`block_release`（`box_pointer` 已删；`Box[T]` 的借用/搬出契约见本节末）：

| 函数 | 签名 | 作用 |
| --- | --- | --- |
| `alloc_bytes` | `(Int) -> *mut U8` | `malloc` |
| `alloc_zeroed_bytes` | `(Int, Int) -> *mut U8` | `calloc(count, bytes)` |
| `realloc_bytes` | `(*mut U8, Int) -> *mut U8` | `realloc` |
| `release_bytes` | `(*mut U8) -> Int` | `free`，回 0 |
| ~~`zero_bytes` / `copy_bytes` / `move_bytes`~~ | ~~`(*mut U8, ..., Int) -> Int`~~ | **已删（2026-12-01）**：它们是「用裸指针手写 `memcpy`」的入口，`Box`/`Block` 与 `*_bytes` 已够用 |

元素大小现在直接由语言的 `sizeof` 内建给出（**实测于 2026-12-04**）：`sizeof(T)` / `alignof(T)` 是编译期常量，在 codegen 折叠成整数字面量（`store i64 8` 之类，IR 里没有任何 `sizeof` 符号，也没有运行期调用），取的是后端存这个类型时用的同一份 ABI 布局（`crates/ql-codegen-llvm/src/emitter.rs` 的 `loadable_abi_layout`）。实测 `sizeof(Int)` = `8`、`sizeof(U8)` = `1`、`sizeof(Pair)`（`Int` + `U8` 两个字段）= `16`、`sizeof(*mut Int)` = `8`、`alignof(U16)` = `2`。所以**旧的见证指针 helper `type_size[T](witness: *mut T) -> Int` 已整个删除**（它做 `(witness + 1) as Int - witness as Int`），`alloc[T](count)` / `alloc_zeroed[T](count)` 也随之**去掉了 `witness: *mut T` 参数**——调用点从 `alloc(witness, 4)` 变成 `alloc(4)`，字节数是函数体内的 `sizeof(T) * count`；`read`/`write`/`release` 是类型化的指针操作（**2026-12-02 实测**：`at`/`get`/`set`/`fill`/`swap`/`realloc_typed` 已删；`release` 留、`release_bytes` 也留）；`Box[T]` 与 `Block` 是两个 `pub struct`（`box_new`/`box_get`（只借，回 `*mut T`）/`box_set`（覆盖前析构旧值）/`box_take`/`box_take_default`/`box_free`/`box_release`（旧名同义），`block_new`/`block_address`/`block_size`/`block_is_empty`/`block_release`）。`block_is_empty` 看的是**地址为 `none`**，不是 `size == 0`。

跨包用这层**不需要**再额外 import helper（**实测于 2026-12-04**，HEAD `b9bb9b2d`：`use std.memory.alloc as alloc` + `let block: *mut Int = alloc(1)` 直接跑通，`write`/`read`/`release`、`Box[Int]` 的 `box_new`/`box_set`/`box_get`/`box_release` 同样只 import 自己要调的入口）。原因是两条 bridge 缺口在这一天补齐：泛型体被复制时会**带着本包的 `extern "c"` 块**（`cf381d96` 修的是私有 `extern` 块被写成 `fn fn` 的问题），以及依赖包**只导出模板、本模块没有实例化**时不再把模板漏给后端（`a8be03c4`）。**仍然限制**：泛型体调用本包**私有**（非 `pub`）helper 时，消费方照旧报 `unresolved value` 之类，所以 `std.memory` 的 `alloc_bytes`/`release_bytes` 等保持 `pub`；`std.array` 的 `vec_alloc`/`vec_release` 同理。

**订正（2026-12-05，`task-119`）**：上面“只 import 自己要调的入口”对**模块别名**写法不成立——`use std.memory as memory` 后 `memory.alloc(1)` 报 `unresolved value `alloc_bytes``、`memory.release(pointer)` 报 `unresolved value `release_bytes``。原因：泛型体被复制进消费包后，函数体里的裸名 helper 需要一条局部 `const alloc_bytes = __ql_bridge_...` 别名，而 helper 转发在“消费包用模块别名导入该模块”时被跳过了（模块别名让 extern pass 看起来已处理该符号，实际它只搬运消费包源码引用的符号，不搬运复制体里才出现的符号）。已修：泛型体复制的 helper 现在按「导出声明 / 局部 `const` 别名」两段渲染，声明只发一次、别名始终补上（私有 helper 仍然是整段复制）。回归 `crates/ql-cli/tests/project_run_dependency_memory_generics.rs`（exit 42）。**仍然限制**：值位置泛型实参 `memory.alloc[Int](1)` 未支持（值位置不能写类型实参，见 `docs/design/syntax.md:448`、`:1331`），要靠返回类型标注或推断，例如 `let pointer: *mut Int = memory.alloc(1)`。

**2026-12-07 `Box[T]` 所有权契约（不改编译器 ABI / `.qi` schema）**：`box_get` 原先 `-> T` 值返回，和搬出/释放入口同时存在时会给带析构的载荷造出**两个所有者**（dropprobe p03：`Box[Leaf]` 读一次后析构两遍）；`box_set` 直接写穿槽位则**漏析构**旧载荷（p04）。今天库层改为：`box_get` 只借、回 `*mut T`（读值写 `unsafe { *pointer }`）；`box_set` 先把旧值搬进 `T` 局部让它在写回前析构（与 `Vec.set` 同款 `if true` 块）；`box_take` 搬出载荷并释放空块（所有权恰好转移一次）；`box_take_default` 换入新值、交回旧值、`Box` 继续有效；`box_free` 先过 `block_is_owned`（`HeapValidate`）闸门，非存活块返回 `1` 且不碰内存、不析构，因此没有 double-drop / double-free；`box_release` 是 `box_free` 的同义旧名。**为什么不用回调 `with(f)`**：回调要跨包传函数值并实例化新的泛型结果类型 `R`，跨包泛型桥今天只对「已镜像的 pub 表面」有实测证据，闭包 ABI 在泛型体复制路径上没有实测；`-> *mut T` 与 `Vec.get` 的既有形状一致，`.qi` 只需把 `-> T` 改成 `-> *T`。代价是借用指针在 `box_set` / `box_free` 之后失效（与 `Vec.get` 同一套）。验收：`packages/memory/tests/smoke.ql` 的 `box_ownership_level` 与项目例 `176_memory_box_ownership`。

### `std.io`：文件

读写走 C 的 `stdio`。**订正（2026-12-02，实测于 2026-12-02，HEAD `4c350b21`）**：公开面**没有一个 `-1`/`Int` 状态码**了——整层是 `Result[T, IoError]`，`IoError` 是 10 个变体的枚举（`Open`/`Read`/`Write`/`Seek`/`Close`/`Remove`/`Rename`/`CreateDir`/`RemoveDir`/`Alloc`，`stdlib/packages/io/src/lib.ql:85-96`）。`-1` 只在包内 `extern "c"` 声明与私有 helper 里出现。下面这一段是**历史形态**，保留它是为了说明为什么这层要改；今天的公共面见本节末那张 2026-12-02 的签名表。

> **订正（2026-12-02，实测于 2026-12-02，HEAD `4c350b21`）**：本节 2026-12-01 的版本写「`std.io` 的公共面已迁到 `File` 方法 + `OpenMode`/`SeekFrom` 枚举，但**没有**换成 `Result[T, IoError]`——**`IoError` 在 HEAD 不存在**（`Select-String 'IoError'` 0 命中），io 的公共面一个 `Result` 都不返回」「`Result[T, IoError]` 是**提案**」。**这段今天完全反过来了**：`IoError` 存在（`stdlib/packages/io/src/lib.ql:85`，10 个变体），公共面**每一个可失败入口都回 `Result`**（`open`/`read`/`write`/`seek`/`size`/`close`/~~`close_handle`~~/`close_file`/`write_file`/`read_file`/`remove_file`/`rename_file`/`create_dir`/`remove_dir`；**2026-12-05 订正**：`close_handle` 已随 `FileHandle` / `File.view` 的删除一起消失，这一句列的是 2026-12-02 的历史面），只有 `exists` / `is_open` / `free_string` / `join_path` 不是 `Result`。`Result[T, IoError]` 不再是提案，它就是今天的样子。
>
> 形状也定下来了（**2026-12-02 的面，即历史**）：`open` 回 `Result[File, IoError]`，`File` 是**拥有者**（带 `impl Drop`、不可复制，只有 `close(move self) -> Result[Int, IoError]` 与 `view(var self) -> FileHandle`）；六个文件动作在可复制的 `FileHandle` 上（`is_open`/`read`/`write`/`seek`/`size`/`close`），用 `file.handle.read(...)` 这种形式调用。`close_file`、`File.close`、以及 `File` 的析构走同一个私有 `release_record`。**订正（实测于 2026-12-05）**：`&self` 落地后这层拆分没有了——六个动作就是 `File` 自己的方法（`is_open`/`read`/`write`/`seek`/`size` 是 `&self`，`close` 是 `move self`），`FileHandle` / `File.view` / `close_handle` 已删，调用写作 `file.read(...)`。下表是那个历史面的清单。
>
> 包内**已经用上 `?`**：`write_file`（`io/src/lib.ql:329-336`）与 `read_file`（`:345-365`）都写成 `let file: File = open(path, OpenMode.Read)?`，不再手写 `match`。

**为什么这一层的 `-1` 曾经会咬人（2026-12-01 实测；2026-12-02 逐条复测，三条都已随 `4c350b21` 失效）**：①**已不成立（2026-12-02）**：旧版此处写 `string.index_of("abc", "z")` 回 `-1` 被当退出码传出去——`index_of` 今天回 `Option[Int]` 而不是 `-1`，`Option` 不能当 `Int` 用，编译期就拦住（**2026-12-02 实测**：`byte_at`/`index_of`/`last_index_of` 三个都是 `Option[Int]`）；②**已不成立（2026-12-02）**：旧版此处写「`open` 对打开失败的路径**仍回一个 `File`**，错误要等到后面某个 `write` 才以 `-1` 出现」——今天 `open` 回 `Result[File, IoError]`，失败当场是 `Err(IoError.Open)`，构造不出半坏的 `File`（`io/src/lib.ql` 的 `open` 注释：「There is no half built `File`: a caller never has to interrogate the result of a failed open」）；③**已不成立（2026-12-02）**：旧版此处写“`File` 在 HEAD **没有 `impl Drop`**，写 10000 字节后忘了 `close`、在同一进程里读回只有 **8192** 字节”——`impl Drop for File` 已随 `c35b615c` 落地，**忘 `close` 也会真的落盘**：`target/lead/probe/io-close` 写 10000 字节、全程不调 `close`，`ql run` exit 0、文件 10000 字节。所以“必然结果”只剩前两条：`-1` 当退出码、失败不返回 `Result`；第 ③ 条曾经是“没有析构”的代价，而那个代价已经付掉了。

上面那张 `-1` 时代的表**已经过期**（2026-12-02 实测）。今天的公共面是（全部来自 `stdlib/packages/io/src/lib.ql` 与生成的 `stdlib/packages/io/std.io.qi`）：

| 函数 | 签名（`io/src/lib.ql` 行号） | 语义 |
| --- | --- | --- |
| `IoError`（enum） | `{ Open, Read, Write, Seek, Close, Remove, Rename, CreateDir, RemoveDir, Alloc }`（`:85-96`） | 一个变体一个操作；不带 `errno` |
| `OpenMode` / `SeekFrom`（enum） | `{ Read, Write, Append }` / `{ Start, Current, End }`（`:118`/`:125`） | — |
| ~~`FileHandle`（struct）~~ | `{ record: *U8 }`（`:135`），6 个方法（`:139-245`） | **历史（2026-12-02 面，2026-12-05 已删）**：可复制视图 |
| ~~`FileHandle.is_open`~~ | `(self) -> Bool`（`:143`） | **历史**；现在是 `File.is_open(&self)` |
| ~~`FileHandle.read`~~ | `(self, buffer: *U8, capacity: Int) -> Result[Int, IoError]`（`:156`） | **历史**；现在是 `File.read(&self, ...)` |
| ~~`FileHandle.write`~~ | `(self, contents: String) -> Result[Int, IoError]`（`:175`） | **历史**；现在是 `File.write(&self, ...)` |
| ~~`FileHandle.seek`~~ | `(self, offset: Int, from: SeekFrom) -> Result[Int, IoError]`（`:193`） | **历史**；现在是 `File.seek(&self, ...)` |
| ~~`FileHandle.size`~~ | `(self) -> Result[Int, IoError]`（`:213`） | **历史**；现在是 `File.size(&self)` |
| ~~`FileHandle.close`~~ | `(move self) -> Result[Int, IoError]`（`:242`） | **历史**；现在是 `File.close(move self)` |
| `File`（struct） | `{ record: *U8 }`，`impl Drop` | **拥有者且调用面**，不可复制；析构关文件；`is_open`/`read`/`write`/`seek`/`size` 是 `&self` 方法、`close` 是 `move self`（**实测于 2026-12-05**） |
| `File.close` | `(move self) -> Result[Int, IoError]`（`:266`） | 显式提前关闭 |
| ~~`File.view`~~ | `(var self) -> FileHandle`（`:275`） | **历史（2026-12-05 已删）**：取可复制视图 |
| `open` | `(path: String, mode: OpenMode) -> Result[File, IoError]`（`:284`） | 失败即 `Err(IoError.Open)`，不存在半坏的 `File` |
| ~~`close_handle`~~ | `(handle: FileHandle) -> Result[Int, IoError]`（`:314`） | **历史（2026-12-05 已删）**：关视图 |
| `close_file` | `(file: File) -> Result[Int, IoError]`（`:322`） | 等于 `file.close()`；要状态值时用它，不要状态值时 `defer file.close()` |
| `write_file` | `(path: String, contents: String) -> Result[Int, IoError]`（`:329`） | `Ok(写入字节数)`；内部 `open? + write? + close?` |
| `read_file` | `(path: String) -> Result[String, IoError]`（`:345`） | `Ok(整个文件)`，`String` 的字节长度就是文件大小；**本包分配，要 `free_string`** |
| `exists` | `(path: String) -> Bool`（`:370`） | 把**目录算存在** |
| `remove_file` | `(path: String) -> Result[Int, IoError]`（`:386`） | — |
| `rename_file` | `(from: String, to: String) -> Result[Int, IoError]`（`:402`） | — |
| `create_dir` / `remove_dir` | `(path: String) -> Result[Int, IoError]`（`:426`/`:442`） | `create_dir` **不建中间目录** |
| `join_path` | `(parent: String, child: String) -> String`（`:473`） | `/` 拼接，父串已尾随分隔符就不重复插；**要 `free_string`** |
| `free_string` | `(text: String) -> Int`（`:538`） | 释放 `read_file`/`join_path`/`concat` 这类本包分配的 `String` |

**2026-12-02 实测**：`std.io` 今天 **12 个自由函数 + 8 个方法 = 20 个 `pub fn`**，`src/lib.ql` 741 行、`tests/smoke.ql` 823 行。上表每一行都可以在 `stdlib/packages/io/std.io.qi` 里逐字对上。（2026-12-06 订正：`std.io` 今天是 **18 = 11 自由 + 7 方法**（多出 `IoError.code`）、`lib.ql` 705 行、smoke 871 行；表中的 12 + 8 = 20 与 823 行是 2026-12-02 的历史值。）

**上表的订正（2026-12-01，按 HEAD `61fbcbf4` 快照逐条实测）**：旧表列了 `append_file`、`create_file`、`file_size`、`read_all` 四个函数——**它们在 HEAD 里一个都不存在**（`Select-String 'append_file|create_file|file_size|read_all'` 在 `stdlib/packages/io/src/lib.ql` 0 命中）；`read_file` 的签名也被写反了：它不是“读进调用方缓冲”的 `(String, *mut U8, Int) -> Int`，而是**返回新分配 `String` 的**；`(String) -> (String, Int)` 是 2026-12-01 的形态，**2026-12-02 实测已经是 `(path: String) -> Result[String, IoError]`**（`io/src/lib.ql:345`；旧引 `:266` 已失效，那一行今天是 `pub fn close(move self) -> Result[Int, IoError]`）。`read_all` 这个名字从来没有过。同理 `File.size()` 有、`file_size(path)` 没有——要区分文件与目录只能靠 `exists` + `open`/`read` 的返回值。

路径必须是 **NUL 结尾**的 C 串，而 `String` 的 ABI 不带终结符，所以每个入口先把路径 `malloc` 复制成 C 串、用完释放——这是这层唯一非「薄封装」的地方（`c_string` 是包内非导出 helper）。`read_file` 返回的 `String` 由本包分配，**必须**用 `free_string` 释放；对字面量调用 `free_string` 是调用方错误（字面量在只读数据段，不是堆块）——**2026-12-05 起这个错误由运行时拒绝并返回非零，不再崩进程**：`free_string` 先经 `std.memory.block_is_owned`（Win32 `HeapValidate(GetProcessHeap(), 0, block)`）确认指针是本进程堆上的存活块，不是就返回 `1` 且**不动内存**（fail-closed，调用方可以判断后继续）；旧行为（实测 `free_string("abc")` 直接崩溃，exit **-1073740940**（`0xC0000374` 堆损坏，`target/api-audit/probe/q33-free-literal`））已不复现。代价是每次释放多一次 `HeapValidate`：ownstring 3M 次实测 **+89ns/次、约 +9%**。两个限制：守卫只在 Win32 可用；ABA 场景挡不住（地址被复用后旧指针看起来又"存活"）。同一守卫覆盖 `std.memory.release_bytes`/`release`/`box_release`/`block_release` 与 `std.array.vec_release`（`Vec.free` 方法转发到它），语义一致：存活块照旧释放并返回 `0`，非存活块返回 `1`、内存不动。

**生命周期（2026-12-08 复核）：`File` 随作用域自动关闭。** `impl Drop for File` 在作用域出口 `fclose`（先刷用户态缓冲、再关句柄），所以常规写法是`let file: File = open(path, mode)?; file.write(...)`，**不写 `close`**，内容照样完整落盘；回归 `ramdon_tests/executable_examples/188_file_scope_drop_flush`（写 10000 字节不 `close`，函数返回后重开读回 10000）与 `189_file_drop_releases_handle`（析构后同一路径立刻可删、可重写，证明句柄已释放）。**显式 `close` 只在三处用**：①需要提前释放（同一路径马上要重开读、收尾要删文件、长作用域里尽早放手）；②需要 `close(move self) -> Result[Int, IoError]` 的关闭状态（析构会丢弃状态）；③过渡期的 `defer file.close()`。`File.close` / `close_file` / 析构走同一个私有 `release_record`（先到先 `fclose`，后到返回成功）。`read_file` / `join_path` 返回的 `String` 仍然**不**随析构释放，要 `free_string`（`String` 是上方规则 8 的唯一豁免）。**2026-12-09 补充**：`ql test stdlib` 侧新增 `stdlib/packages/io/tests/scope_drop.ql` 钉同一契约——写 10000 字节不 `close`、函数返回后逐字节读回并校验 4095/4096 缓冲边界；写句柄按值移入被调函数、被调作用域结束后同一路径可重开且可 `remove_file`（Windows 上单次关闭的判别）。

### 为什么这不是语言特性

三个包拿到的能力全部来自 `extern "c"` 加裸指针，**没有任何一条进了编译器**：没有新增语法，没有新增内建类型，没有改类型检查，也没有改 codegen。代价是要碰裸指针的地方都得进 `unsafe {}`（不是调用这些函数时进：`extern` 调用本身不要求 `unsafe`）——`ql check` 实测：`*p` 报 `dereferencing a raw pointer requires an `unsafe` block`，`p + 1` 报 `raw pointer arithmetic requires an `unsafe` block`。所以这层给的是**库能力**，不是**语言能力**：它没有给语言加析构函数、没有加所有权转移、没有加 prelude（`Result`/`Option` 仍要 `use`）——**注（2026-12-01，2026-12-02 订正）**：`impl Drop for X` 后来由编译器侧单独实现了（包内可用；跨包 glue 已于 2026-12-01 晚由 `60824e8c` 补上，见 [stdlib-api.md §2 规则 8](stdlib-api.md)），不是这三个包带来的，本节其余结论不受影响；**2026-12-02：`std.io` 已经用上它**（`File` 带 `impl Drop`，详见 [destructors.md 第十节](destructors.md)）；也**没有**让 `String` 在库层变得可索引——那一层是编译器侧在 2026-12-05 补的（`s[i]` 读第 `i` 个字节、`for byte in s` 按字节迭代，见 [当前支持基线](/roadmap/current-supported-surface)）；本节写作时 `s[0]` 报 `indexing is not supported on type `String``、`a + b` 报 `binary operator + expects numeric operands`，后者 2026-12-05 复测仍成立，见 [当前支持基线](/roadmap/current-supported-surface)。**订正（2026-12-02，实测于 2026-12-02）**：旧句里的第三条「`s.len()` 仍报 `unknown member `len` on type `String`」**今天不成立**——`std.string` 已有 `extend String { len }`（`stdlib/packages/string/src/lib.ql:617`，18 个方法）。消费方 `use std.string.String.{byte_at, len}` 之后 `text.len()`、`text.byte_at(0)` 都能编译并运行（探针 `target/docs-result/probes/m1`，exit 234 = 6 + 228）；**但** `use std.string.String.len as len` 再写 `len(text)` 会报 `does not support imported value lowering yet`（同目录实测），所以 `len` 这种名字要走**方法语法**，不要当自由函数调。

这层带来的新约束只有一条，但它会咬人：**导出名仍必须全库唯一**。（2026-12-06 订正：并 `std.sync` 后 17 包合计 **255 = 154 自由 + 101 方法**，见本节开头总表；下面这句“十个包 159 / 12 包 178 / 179”是历史层，且旧口径的逐包相加今天复算不出同一组数。）十个包写作时合计 **159** 个 `pub fn`（152 自由 + 7 方法，订正：旧值为 155）。**再订正（2026-12-02，实测于 2026-12-02，12 个包）**：**178 个 `pub fn` = 140 个自由函数 + 38 个方法**（**2026-12-04 复测 179 = 139 + 40**）；自由函数里只有一个名字跨包撞：`write`（`std.memory` 的 `write[T](pointer: *T, value: T) -> Int` 对 `std.out` 的 `write(text: String) -> Option[Int]`）。旧句列的「5 组重名——`at`（`std.array` 对 `std.memory`）、`contains`/`index_of`/`is_empty`/`len`（`std.array` 对 `std.string`）」**今天一条都不成立**：`std.memory` 的 `at`/`get`/`set`/`fill`/`swap` 已删，`std.string` 的 `contains`/`index_of`/`is_empty`/`len` 已变成 `extend String` 的方法——方法不占自由符号表，`ql run` 不会为它们报下面这条。两个包同时在直接依赖图里、且这些同名函数真被调用到时，`ql run` 报：

```
error: `ql run` found conflicting direct dependency public function imports for `len`
note: first package: `std.array`
note: conflicting package: `std.string`
hint: rename one import (`use dep.describe as other_name`) so each package gets its own local name, or call through a module alias (`use dep as name`)
```

`ql check` 不报，只有 `ql run`/`ql test` 报。**订正（2026-12-05）**：这条只对**扁平**导入成立——`use a.twice as twice` 与 `use b.twice as twice` 同时出现才报（本次实测的提示文案见上）；`use a as alpha` + `use b as beta` 之后 `alpha.twice(10) + beta.twice(10)` 在项目模式里 `ql run` 退出 72 通过（探针 `target/lead13/rule10`）。**订正（2026-12-01）**：旧句“改名导入也不救——判重按**原始符号名**，与 `as` 后的别名无关”**是错的**。实测：两个包各用不同别名导入同名函数（`use std.array.len as array_len` + `use std.string.len as string_len`）**exit 5 通过**（`target/api-audit/probe/q25-name-collision`）；只有**裸名**导入才报上面这条（`q26-collide-bare`）。所以 `as` 能救调用点，救不了符号表。这与 §4 第 3 条、§6 第 5 条是同一件事，`std.string` 的 `order` 让位 `compare` 就是它的第一次实战。要真正解开，仍等 §6「需要补的语言能力」第 1 条（包限定调用在 codegen 落地）。

### 还在的东西

- 三个包的 `.qi` 已提交，`ql project emit-interface --check stdlib` 对十一个成员各回 `ok interface`。**再测（2026-12-02，实测于 2026-12-02）**：`stdlib` 是 12 个包 + 1 个示例，`emit-interface --check` 回 **13 个 `ok interface`**，`ql check --sync-interfaces stdlib` 是 **14 行 `ok:`**；仓库里 13 个 `.qi`（12 个包各一个 + `stdlib.starter` 一个）。**2026-12-06 订正**：`std.sync` 并入后 17 个包 + 1 个示例，`emit-interface --check` 回 **18 个 `ok interface`**、`check --sync-interfaces` **19 行 `ok:`**、仓库里 **18 个 `.qi`**。
- 本节所有行为由 `stdlib/packages/{string,memory,io}/tests/smoke.ql` 覆盖（**382 / 338 / 871** 行；2026-12-06 实测，`(Get-Content …).Count`。2026-12-02 的旧值依次是 381 / 324 / 823，更早是 360 / 264 / 635、352 / 249 / 332），`ql test stdlib --link-input` 全绿（**2026-12-06 实测 24 passed / 0 failed**；2026-12-02 是 13 passed，HEAD 快照上是 11 passed）。
- 下面这段是一个**今天能跑**的消费包（`[dependencies]` 写 `"std.io"` / `"std.memory"` / `"std.option"` / `"std.result"` / `"std.string"` 的本地路径），`ql run` 退出 **42**：

```ql
use std.io.free_string as free_string
use std.io.read_file as read_file
use std.io.write_file as write_file
use std.io.IoError as IoError
use std.memory.alloc_bytes as alloc_bytes
use std.memory.release_bytes as release_bytes
use std.option.Option as Option
use std.option.unwrap_or as unwrap_or
use std.result.Result as Result
use std.result.is_err as is_err
use std.result.unwrap_ok_or as unwrap_ok_or
use std.string.String.{byte_at, len}

fn main() -> Int {
    let text = "你好"
    if text.len() != 6 {
        return 1
    }
    let raw = alloc_bytes(8)
    let released = release_bytes(raw)
    let wrote: Result[Int, IoError] = write_file("notes.txt", "abcd")
    if is_err(wrote) {
        return 2
    }
    let wrote_ok: Int = unwrap_ok_or(wrote, 0 - 1)
    let loaded: Result[String, IoError] = read_file("notes.txt")
    if is_err(loaded) {
        return 3
    }
    let contents: String = unwrap_ok_or(loaded, "")
    let length: Int = contents.len()
    let first_opt: Option[Int] = contents.byte_at(0)
    let first: Int = unwrap_or(first_opt, 0 - 1)
    let freed = free_string(contents)
    if released == 0 && wrote_ok == 4 && length == 4 && first == 97 && freed == 0 {
        return 42
    }
    return 0
}
```

示例里 `你好` 的 `text.len()` 是 `6`，`write_file` 回 `Ok(4)`、`read_file` 回来的 `String` 长度是 `4`、首字节 `97`（`a`）——四个数都是实测值。

**2026-12-02 实测**：上面这段在探针 `target/docs-result/probes/io` 上 `ql run` 退出 **42**。下面四处写法是被今天的工具链逼出来的，抄的时候照抄：①`len`/`byte_at` 是 `extend String` 的方法，要用 `use std.string.String.{byte_at, len}` 这种**分组方法导入**，再写 `text.len()`；写 `use std.string.len as len` 再加 `len(text)` 会报 `does not support imported value lowering yet`。②`Result` 的 `is_err`/`unwrap_ok_or` 是**自由函数**（`std.result`），不是 `wrote.is_err()` 那种方法——`Option`/`Result` 的方法形态还没落地（[builtin-methods.md](builtin-methods.md) 里 Option/Result 那一节是提案）。③把一个导入函数的返回值直接嵌进另一个导入调用（`unwrap_or(div(x, 4), 0)`）会报 `does not support imported value lowering yet`，所以先把 `Result`/`Option` 落到带标注的 `let` 再取。④`write_file` 的相对路径按**进程工作目录**解析，与包目录无关；上一级目录不存在时是 `Err(IoError.Open)`。

## 8. 已落地的控制台层：`std.out` / `std.input`

§7 的十包之后落地了**两个控制台包**（`b4cf94cc`）：`std.out` 写 stdout/stderr，`std.input` 读 stdin。它们与 §7 的三个包同类——纯 Qlang 写在 `extern "c"` 上，**没改编译器一行**——但职责是**进程的标准流**，不是堆也不是文件。

**包名与目录名不是一个词**：`std.input` 的目录是 `stdlib/packages/in`，因为 `in` 是词法关键字（`in_*` 谓词、`for … in`），目录名照搬会撞；`[package] name` 是 `std.input`，`use` 前缀写 `std.input.read_line`。

判定：`F:\qlang\target\lead9\debug\ql.exe`，HEAD `4c350b21`，测量时间 2026-12-02。表里每一行都在 `stdlib/packages/out/std.out.qi` 与 `stdlib/packages/in/std.input.qi` 里逐字出现。

| 包 | `src/lib.ql` | `pub fn` | `tests/smoke.ql` |
| --- | --- | --- | --- |
| `std.out` | **741** 行 | **12 自由函数 + 10 个 `Line` 方法 = 22** | **179** 行 |
| `std.input` | **380** 行 | **4**（0 个方法） | **113** 行 |

**订正（2026-12-05 实测，`task-119` 清理后，HEAD `7ec2ed0f`）**：上表是 2026-12-02 的面。今天 `std.out` 是 **741** 行 / **12 自由函数 + 10 个 `Line` 方法 = 22** / smoke **179** 行——按审计 §5.1 的零调用名单删了 `write_error` / `write_error_line` / `write_error_bytes` / `print_u64` / `Line.repeat_byte` 五个 `pub fn`（仓内零调用、文档里没有公开契约，见下表已删的行），`print_u64` 的私有 `format_u64` 也一并消失。同一名单里 `or` / `or_ok` / `print_line` / `print_line_bool` / `print_line_hex` / `print_line_int` 也是仓内零调用，但它们是已发布的公共面，**保留**，源码里各加了一行中文保留说明。名单里的 `File.view` 在 2026-12-05 的 `&self` 收口里已随 `FileHandle` 先删掉了，不属于这次清理。

### `std.out`：失败是 `Option[Int]`，不是 `-1`

每个写函数都回 `Option[Int]`：`Option.Some(写入字节数)` 或 `Option.None`（`_write` 报负值、或描述符被拒）。**没有 `-1` 哨兵**——理由与 [stdlib-api.md §2](stdlib-api.md) 规则 5 一致：负数一旦回到 `Int`，就会被 `main` 当退出码传出去，而进程退出码是这门语言另一个结果通道。

**跨包桥缺陷（2026-12-05 修，`task-119`）**：只依赖 `std.out` + `std.string` 的消费包写 `use std.out.Line as Line` + `text.len()`（`len` 来自 `extend String`）时，`Line.write_out_line(move self) -> Option[Int]` 里的 `Option` 定义在 `std.option`——这对消费包只是**传递依赖**。此前方法桥只登记“同包候选”的类型依赖，`Option` 不被记为需要，类型声明阶段就不把 `std.option.Option` 转发进消费包，前端先报 `unresolved type `Option``，随后整个 `extend String` 转发集合被丢，表现为 `unknown member `len` on type `String``。修法：方法桥与函数桥一样，把签名里从别的包 import 的类型按**定义包路径**记进 `required_types_by_module_path`；类型声明阶段本来就会沿引用闭包加载定义包，因此 `Option` 能被转发。回归 `crates/ql-cli/tests/project_run_dependency_out_without_option.rs`（exit 42）。

| 函数 | 签名 | 语义 |
| --- | --- | --- |
| `write` | `(text: String) -> Option[Int]` | 写到 stdout |
| `write_line` | `(text: String) -> Option[Int]` | 写文本 + 一个换行 |
| `write_bytes` | `(buffer: *const U8, count: Int) -> Option[Int]` | 裸字节到 stdout |
| `write_newline` | `() -> Option[Int]` | 一个换行 |
| `print_int` / `print_line_int` / `print_bool` / `print_line_bool` / `print_hex` / `print_line_hex` | `(value) -> Option[Int]` | 按类型分名字的打印 |
| `print_line` | `(text: String) -> Option[Int]` | 与 `write_line` 同形；`print_*` 是给「按类型选名字」那一族的统一前缀 |

**为什么每个打印都是分名字而不是重载**：同一个模块里两个 `pub fn print` 能编译，但**过不了跨包桥**——桥按符号名生成 forwarder，`print(Int)` 与 `print(String)` 都变成 `__ql_bridge_std_out_print`，链接期重定义。所以 `print_int`/`print_bool`/`print_hex` 与 `std.strconv` 的 `format_int`/`format_hex`/`format_bool` 是同一套让步。

### `Line`：没有可变参数时的拼行

语言没有可变参数、没有格式串、也没有 `"
"` 这样的转义（`"
"` 是两个字节 `\` 和 `n`），所以「一行由几段组成」只能由调用方逐段喂：

| 方法 | 签名 | 语义 |
| --- | --- | --- |
| `line_new`（自由函数） | `() -> Line` | 造一个空 builder |
| `text` | `(var self, part: String) -> Int` | 追加一段文本 |
| `number` / `hex` / `radix` / `boolean` / `byte` | `(var self, value…) -> Int` | 按类型追加一段 |
| `pad_to` | `(var self, width: Int) -> Int` | 补到指定宽度 |
| `len` | `(self) -> Int` | 已经攒了多少字节 |
| `finish` | `(move self) -> String` | 收尾，把缓冲交给调用方 |
| `write_out_line` | `(move self) -> Option[Int]` | 收尾并写一行（stdout） |

`Line` 带 `impl Drop`，但**它不自带 `String`**：`finish` 交回的是一个 `String`，`String` 不能实现 `Drop`（它是 `{pointer, length}` 记录，不是 struct），所以那块内存**由调用方**用 `std.io.free_string` 释放。`finish` 与 `Drop` 的分工是：`finish(move self)` 交出缓冲；没 `finish` 就作用域结束的 builder 由 `Drop` 释放缓冲（不产出文本）。所有追加方法都是 `var self`，所以绑定必须 `var`：

```
error: cannot call a `var self` method through immutable binding `builder`; declare it with `var`
```

### `std.input`：没有输入了，就没有值

| 函数 | 签名 | 语义 |
| --- | --- | --- |
| `read_byte` | `() -> Option[Int]` | 一个字节（`Some(0..=255)`）；`None` 是流结束或读被拒 |
| `read_all` | `() -> Option[String]` | 剩下全部字节，行终止符在内；本包分配，**要 `free_string`** |
| `read_line` | `() -> Option[String]` | 一行（不含终止符）；本包分配，**要 `free_string`** |
| `read_int` | `() -> Option[Int]` | 读一行并解析成 `Int`；解析失败也是 `None` |

`std.input` 的四种形状都是 `Option`：**「没有更多输入」不是错误**，用裸 `Bool` 或 `-1` 表达都会让「流的结束」和「读失败」混成一个值；`read_int` 的解析失败同样用 `None`，因为它已经把那行消耗掉了，调用方无法补救——要同时拿到文本与解析结果，自己 `read_line` 再 `std.strconv.parse_int`。

`read_line` 一次读**一个字节**（不预读、不会吃掉下一行），代价是 1 MB 重定向流上 2216 ms 对分块读的 71 ms；`read_all` 是分块形状（4 KiB 一次）。包内注释记了这两组测量，选「慢但对」的理由是：分块读会多读进下一行，而标量 `static` 现在有真实存储（`6b67e8df`，2026-12-03），把多读的字节存进包级 static 是可行的；这一步还没做，所以 `read_line` 仍是慢形状。

### 一个能跑的示例

```ql
use std.out.Line as Line
use std.out.line_new as line_new
use std.out.print_line as print_line
use std.out.print_line_bool as print_line_bool
use std.out.print_line_hex as print_line_hex
use std.out.print_line_int as print_line_int
use std.input.read_line as read_line
use std.option.Option as Option

fn main() -> Int {
    let wrote = print_line("hello");
    let number = print_line_int(42);
    let flag = print_line_bool(true);
    let hexed = print_line_hex(255);
    var builder: Line = line_new();
    builder.text("count=");
    builder.number(7);
    let finished: String = builder.finish();
    let printed = print_line(finished);
    let maybe: Option[String] = read_line();
    let size: Int = match maybe {
        Option.Some(text) => 1,
        Option.None => 0,
    };
    return 42
}
```

**2026-12-02 实测**：探针是一个本地 scratch 工程（`[dependencies]` 里 `"std.out"` / `"std.input"` 写本地路径；不入库，故没有可复算的仓库内路径）`ql run` 退出 **42**，屏幕上依次是 `hello`、`42`、`true`、`ff`、`count=7`。这段也把两件今天做不到的事写在注释之外：`read_line()` 的返回值**不能**再调 `std.string` 的 `len`（跨包导入值 lowering 会报 `does not support imported value lowering yet`），所以示例用 `match` 只取「有没有读到」；`Line` 的 `var self` 方法要 `var builder`。

## 并发任务类型 `Task[T]`

`Task[T]` 是编译器内建（builtin）的仿射句柄类型，不是 stdlib 包：`go f(args)` 产出 `Task[T]`，`join()` 取回 `T` 并消费句柄，`cancel()` 置协作取消位并消费句柄。完整语义、运行时 ABI 与迁移规则见 [并发模型（规范）](/design/concurrency)。

- 已实现（S1.5/S3，实测于 2026-12-06）：`join` / `try_join` / `cancel` / `check_cancelled` / 内部 detach 句柄方法；语句形式 `go f();` 挂当前 nursery，`scope {}` 作用域结束前 join 全部子任务。`try_join()` 返回 `Option[T]`（`std.option.Option`；读取返回值需在调用模块 `use std.option.Option as Option`），未完成时任务转后台并返回 `Option.None`。
- `std.task` 包（S3，实测于 2026-12-06）：`stdlib/packages/task` 提供 `yield()` / `cancelled()` / `detach[T](t: Task[T])`。`detach` 走内部句柄方法，调用处实参类型需可从上下文推出（`let handle: Task[Int] = go f()` 或具体句柄绑定）。
- 旧语法 `async fn` / `await` / `spawn` / `for await` 已在 S2 删除，解析即报迁移诊断；存量代码用 `ql fix --async` 迁移。
