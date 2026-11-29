# Stdlib Generics and Collections Roadmap

> 最后同步：2026-11-29。能力清单以 [当前支持基线](/roadmap/current-supported-surface) 为准；本页只保留 stdlib 的判断与剩余工作。

目标是让 `stdlib` 成为真实项目可消费的普通 Qlang workspace，而不是测试夹具。

## 已落地

- 包：`std.core`、`std.option`、`std.result`、`std.array`、`std.test`。
- generic carrier：`Option[T]`、`Result[T, E]`。
- `std.core` 聚合、布尔聚合、顺序判断和中位数只保留 canonical length-generic helpers：`sum_ints`、`product_ints`、`average_ints`、`max_ints`、`min_ints`、`median_ints`、`all_bools`、`any_bools`、`none_bools`、`is_ascending_ints`、`is_descending_ints`。
- `std.array` 有 canonical length-generic access/query/count/mismatch helpers、Int/Bool aggregate facade、`reverse_array[T, N]` 和 `repeat_array[T, N]`；Int/Bool aggregate facade 委托 `std.core` canonical aggregate helpers。
- `std.option` / `std.result` 只保留 generic carrier API；`IntOption` / `BoolOption` / `IntResult` / `BoolResult` 等 concrete carrier API 已删除。
- 数组长度泛型参数可作为 `Int` 值读取。
- 重复数组字面量 `[value; N]` 支持整数字面量长度和数组长度泛型。
- dependency generic bridge 支持 wrapper specialization 内继续直调同模块 generic helper，也支持 dependency generic body 内调用直接依赖导入的 generic helper。
- dependency generic bridge 可从外层调用参数/返回上下文推断嵌套 direct-call specialization。
- 单文件和 project 入口共用本地 generic free function direct-call specialization。
- `std.test` 数组 equality/access/query/reverse 断言、聚合断言、顺序断言和状态合并已使用 length-generic 数组入口；equality/access/query/reverse 复用 `std.array` helpers，聚合和顺序断言复用 `std.core` helpers；reverse 断言比较完整反转结果。
- package-local smoke 的状态聚合已使用 length-generic 数组 helper，不再保留 `sum4` / `sum6` 这类测试内固定 arity helper，也不再用 `0` padding 凑固定长度。
- `std.test` 已有 generic `expect_option_*` / `expect_result_*` 断言，package-local smoke 直接覆盖 generic carrier 语义。
- `ql project init --stdlib` 已生成可 `check/run/test` 的模板。

## 事实核对（2026-11-29）

实跑可确认：

- `ql project targets stdlib` 列出 5 个包，每个包一个 `lib: src/lib.ql`。
- `ql check --sync-interfaces stdlib` 通过，exit 0，并逐包输出 `ok interface`。
- 6 个 `.qi` 已提交进 git：5 个包各一个，加 `stdlib/examples/starter/stdlib.starter.qi`。
- `ql project init --stdlib <stdlib 路径>` 生成 `qlang.toml`、`src/lib.ql`、`src/main.ql`、`tests/smoke.ql`。生成后 `check` / `run` / `test` 都能走通。
- `ql test stdlib` 是 5 passed / 1 failed。失败在 `stdlib/packages/test/tests/smoke.ql`，缺 `__ql_bridge_std_core_implies_bool`。
- 标准库用本地路径依赖消费，不是 prelude。

已从实现移除的 API 不要当现状写：`first3_array` / `reverse3_array` / `repeat3_array`、`sum3_int` / `max4_int` / `median3_int` / `all5_bool` / `is_ascending4_int`、`expect_*3/4/5`、`merge_status3/4/5/6`。全仓库已无引用。

## 事实核对后的剩余工作

- generic monomorphization 与 dependency-aware backend 仍缺。codegen 对泛型函数直接拒绝：`LLVM IR backend foundation does not support generic functions yet`（`crates/ql-codegen-llvm/src/emitter.rs:881`）。
- method generic 与 value generic import 仍未做。
- `ql test stdlib` 的 1 个失败要先修掉。

## 下一步顺序

1. 继续修 generic monomorphization 和 dependency-aware backend，让测试和真实项目能直接消费 generic public functions。
2. 为每个 public stdlib API 补 package-local 测试和 downstream consumer smoke。
3. 扩 method/value generic import 和非 direct-call generic 值前，先补清楚 monomorphization contract。

## 规则

- 不新增 `foo3/foo4/foo5` API；先补语言能力，再用 canonical generic API 表达。
- 不把测试 helper 当作标准库 API；测试内聚合也不得新增固定 arity helper。
- 不把 variadic 写进 stdlib 文档，直到语言语法和后端都落地。
- 实现未通过 downstream `ql check/build/run/test` 前，不宣称可用。

## 验证

```powershell
cargo run -q -p ql-cli -- project targets stdlib
cargo run -q -p ql-cli -- check --sync-interfaces stdlib
cargo run -q -p ql-cli -- test stdlib
```
