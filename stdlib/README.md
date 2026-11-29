# Qlang Stdlib

> 最后同步：2026-11-29

`stdlib` 是仓库内的普通 Qlang workspace。它不是内置 prelude，也不是 registry 包。

它由 `stdlib/qlang.toml` 描述，成员是 5 个包和 1 个示例。`ql` 通过本地路径依赖消费它。

## 包

| 包 | 内容 |
| --- | --- |
| `std.core` | Int/Bool 基础运算、区间判断、数组聚合与顺序判断 |
| `std.option` | `Option[T]` 及 `some` / `none_option[T]` |
| `std.result` | `Result[T, E]` 及 `ok` / `err` |
| `std.array` | 数组长度泛型 helpers |
| `std.test` | 6 个泛型断言：`assert_eq` / `assert_ne` / `assert_some` / `assert_none` / `assert_ok` / `assert_err` |

## 示例

`examples/starter` 是 `ql project init --stdlib` 使用的真实 starter 模板。

它同时有 lib 和 bin 两个 target，`src/main.ql` 是 `fn main() -> Int`。

## 推荐 API

`std.core` 只导出泛型与标量 helper。数组聚合与顺序判断按 length-generic 写：

- 聚合：`sum_ints`、`product_ints`、`average_ints`、`max_ints`、`min_ints`、`median_ints`
- 顺序：`is_ascending_ints`、`is_strictly_ascending_ints`、`is_descending_ints`、`is_strictly_descending_ints`
- 布尔聚合：`all_bools`、`any_bools`、`none_bools`

`std.array` 导出数组 helper：

- 访问：`first_array`、`last_array`、`at_array_or`、`len_array`
- 查询：`contains_array`、`count_array`、`count_mismatches_array`
- 变换：`reverse_array`、`repeat_array`
- Int/Bool 聚合：`sum_int_array`、`product_int_array`、`average_int_array`、`max_int_array`、`min_int_array`、`all_bool_array`、`any_bool_array`、`none_bool_array`

`std.test` 只导出 6 个断言，全部返回 `0` 通过、`1` 失败：`assert_eq`、`assert_ne`、`assert_some`、`assert_none`、`assert_ok`、`assert_err`。

它**不包装** `std.core` / `std.array` 的函数——对某个库函数结果的断言由调用方自己写 `assert_eq(max_ints(values), 9)`。断言只回答「这个谓词成不成立」。

**`assert_eq` / `assert_ne` 目前只对 `Int` / `Float` / `Bool` / `String` 可靠。** 数组与枚举的 `==` 在 `ql check` 阶段通过、在 `ql build` 阶段被后端拒绝：

```
error: LLVM IR backend foundation only supports integer, float, bool, or string equality comparisons
```

所以断言两个数组相等要拆成逐元素断言（`assert_eq(left[0], right[0])`）或 `assert_eq(len_array(a), len_array(b))` 加逐元素比较，直到结构相等性落地。

## 已删除的历史 API

- `std.array` 不再导出 `first3_array`、`reverse3_array`、`repeat3_array` 这类固定长度 helper。
- `std.core` 不再导出 `sum3_int`、`max4_int`、`median3_int`、`all5_bool`、`is_ascending4_int`。
- `std.test` 不再导出固定 arity 的 `expect_*3/4/5`、`merge_status3/4/5/6`，以及 `is_status_*` / `expect_status_*` / `merge_status` 薄封装。
- `std.test` 不再导出整套 `expect_*` 转发（83 → 6）：`expect_eq` / `expect_ne` 改名 `assert_eq` / `assert_ne`，`expect_option_some` / `expect_option_none` / `expect_result_ok` / `expect_result_err` 改名 `assert_some` / `assert_none` / `assert_ok` / `assert_err`，其余 77 个转发删除。`merge_statuses` 删除（等价物是 `std.core.sum_ints`）。

新代码只用 length-generic API。重复数组用语言级 `[value; N]`，或 `repeat_array[T, N](value) -> [T; N]`。

## 类型推断边界

- 带载荷的 `Option.Some(...)`、`Result.Ok(...)`、`Result.Err(...)` 可从 payload 推断。
- 零载荷的 `Option.None` 需要显式上下文。
- `none_option[T]()` 可从 typed initializer、typed array item、repeat-array item、tuple item 和 struct field 推断。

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

源码按 package path 导入：

```ql
use std.array.len_array as len_array
use std.option.some as option_some
use std.result.ok as result_ok
use std.test.assert_eq as assert_eq
```

## 创建项目

```powershell
.\target\debug\ql.exe project init D:\Projects\my-qlang-app --stdlib D:\Develop\Projects\qlang\stdlib
.\target\debug\ql.exe project init D:\Projects\my-qlang-workspace --workspace --name app --stdlib D:\Develop\Projects\qlang\stdlib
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

四条都应退出 0。第四条现在是 6 passed、0 failed（2026-11-30 实测）。

`stdlib/packages/test/tests/smoke.ql` 曾经链接失败，缺 `std.core` 的 bridge 符号，
报 `undefined reference to __ql_bridge_std_core_implies_bool`；链接输入顺序改成
消费方在前之后已修。

单独跑一个包要带 `--package`，否则会把整个 workspace 的 smoke 一起跑：

```powershell
.\\target\\debug\\ql.exe test stdlib/packages/core --package std.core
```

不带 `--package` 的 `ql test stdlib/packages/core` 会跑 6 个包、5 个 fail。

## `.qi` 接口产物

- 5 个包的 `.qi` 和 `stdlib.starter` 的 `.qi` 都在版本控制里，共 6 个。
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
